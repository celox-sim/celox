use super::*;

#[test]
fn folds_add_tree_of_bit_extracts_to_popcnt() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            },
            MInst::ShrImm {
                dst: VReg(1),
                src: VReg(0),
                imm: 0,
            },
            MInst::AndImm {
                dst: VReg(2),
                src: VReg(1),
                imm: 1,
            },
            MInst::ShrImm {
                dst: VReg(3),
                src: VReg(0),
                imm: 1,
            },
            MInst::AndImm {
                dst: VReg(4),
                src: VReg(3),
                imm: 1,
            },
            MInst::ShrImm {
                dst: VReg(5),
                src: VReg(0),
                imm: 2,
            },
            MInst::AndImm {
                dst: VReg(6),
                src: VReg(5),
                imm: 1,
            },
            MInst::Add {
                dst: VReg(7),
                lhs: VReg(2),
                rhs: VReg(4),
            },
            MInst::Add {
                dst: VReg(8),
                lhs: VReg(7),
                rhs: VReg(6),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(8),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        9,
    );

    optimize(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(
        insts.iter().any(|inst| matches!(
            inst,
            MInst::Popcnt {
                dst: VReg(8),
                src: _
            }
        )),
        "{insts:#?}"
    );
}

fn deposit_chain() -> MFunction {
    make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            },
            MInst::AndImm {
                dst: VReg(1),
                src: VReg(0),
                imm: 0xf,
            },
            MInst::ShlImm {
                dst: VReg(2),
                src: VReg(1),
                imm: 2,
            },
            MInst::ShrImm {
                dst: VReg(3),
                src: VReg(0),
                imm: 4,
            },
            MInst::AndImm {
                dst: VReg(4),
                src: VReg(3),
                imm: 0xf,
            },
            MInst::ShlImm {
                dst: VReg(5),
                src: VReg(4),
                imm: 8,
            },
            MInst::Or {
                dst: VReg(6),
                lhs: VReg(2),
                rhs: VReg(5),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(6),
                size: OpSize::S16,
            },
            MInst::Return,
        ],
        7,
    )
}

#[test]
fn folds_chunk_deposit_chain_to_pdep() {
    if !crate::native::features::X86Features::detect().bmi2() {
        return;
    }

    let mut func = deposit_chain();
    optimize(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(
        insts.iter().any(|inst| matches!(
            inst,
            MInst::Pdep {
                dst: VReg(6),
                src: VReg(0),
                ..
            }
        )),
        "{insts:#?}"
    );
}

fn byte_enable_spread(size: OpSize) -> MFunction {
    make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size,
            },
            MInst::ShlImm {
                dst: VReg(1),
                src: VReg(0),
                imm: 28,
            },
            MInst::Or {
                dst: VReg(2),
                lhs: VReg(0),
                rhs: VReg(1),
            },
            MInst::LoadImm {
                dst: VReg(3),
                value: 0x0000_000f_0000_000f,
            },
            MInst::And {
                dst: VReg(4),
                lhs: VReg(2),
                rhs: VReg(3),
            },
            MInst::ShlImm {
                dst: VReg(5),
                src: VReg(4),
                imm: 14,
            },
            MInst::Or {
                dst: VReg(6),
                lhs: VReg(4),
                rhs: VReg(5),
            },
            MInst::LoadImm {
                dst: VReg(7),
                value: 0x0003_0003_0003_0003,
            },
            MInst::And {
                dst: VReg(8),
                lhs: VReg(6),
                rhs: VReg(7),
            },
            MInst::ShlImm {
                dst: VReg(9),
                src: VReg(8),
                imm: 7,
            },
            MInst::Or {
                dst: VReg(10),
                lhs: VReg(8),
                rhs: VReg(9),
            },
            MInst::LoadImm {
                dst: VReg(11),
                value: 0x0101_0101_0101_0101,
            },
            MInst::And {
                dst: VReg(12),
                lhs: VReg(10),
                rhs: VReg(11),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(12),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        13,
    )
}

#[test]
fn folds_exact_byte_enable_spread_to_pdep() {
    let mut func = byte_enable_spread(OpSize::S8);
    fold_byte_enable_spread_to_pdep(&mut func);

    assert!(matches!(
        func.blocks[0].insts[12],
        MInst::Pdep {
            dst: VReg(12),
            src: VReg(0),
            mask: VReg(11),
        }
    ));
}

#[test]
fn byte_enable_spread_keeps_bits_that_can_leak_from_the_upper_word() {
    let mut func = byte_enable_spread(OpSize::S64);
    fold_byte_enable_spread_to_pdep(&mut func);
    assert!(matches!(func.blocks[0].insts[12], MInst::And { .. }));

    // Bit 32 survives all three masks. PDEP reads only the low eight bits.
    for bit in 32..36 {
        let mut func = byte_enable_spread(OpSize::S64);
        func.blocks[0].insts[0] = MInst::LoadImm {
            dst: VReg(0),
            value: 1 << bit,
        };
        fold_byte_enable_spread_to_pdep(&mut func);
        assert!(matches!(func.blocks[0].insts[12], MInst::And { .. }));
    }
}

#[test]
fn byte_enable_spread_ignores_upper_bits_outside_the_first_mask() {
    let mut func = byte_enable_spread(OpSize::S64);
    func.blocks[0].insts[0] = MInst::LoadImm {
        dst: VReg(0),
        value: (1 << 36) | 0x5a,
    };
    fold_byte_enable_spread_to_pdep(&mut func);
    assert!(matches!(func.blocks[0].insts[12], MInst::Pdep { .. }));
}

#[test]
fn folds_swar_stride_pack_to_pext_and_absorbs_shift() {
    for (lanes, stride, pre_shift) in [
        (16usize, 2usize, 0u8),
        (15, 2, 0),
        (16, 2, 1),
        (8, 2, 0),
        (5, 3, 0),
    ] {
        let mut insts = vec![MInst::Load {
            dst: VReg(0),
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        }];
        let mut next = 1u32;
        let mut cur = VReg(0);
        if pre_shift > 0 {
            let shifted = VReg(next);
            next += 1;
            insts.push(MInst::ShrImm {
                dst: shifted,
                src: cur,
                imm: pre_shift,
            });
            cur = shifted;
        }
        let mut g = 1usize;
        while g < lanes {
            let active = (0..lanes).fold(0u64, |acc, i| {
                acc | (1u64 << ((i / g) * g * stride + i % g))
            });
            let masked = VReg(next);
            next += 1;
            insts.push(MInst::AndImm {
                dst: masked,
                src: cur,
                imm: active,
            });
            let shifted = VReg(next);
            next += 1;
            insts.push(MInst::ShrImm {
                dst: shifted,
                src: masked,
                imm: (g * (stride - 1)) as u8,
            });
            let combined = VReg(next);
            next += 1;
            insts.push(MInst::Or {
                dst: combined,
                lhs: masked,
                rhs: shifted,
            });
            cur = combined;
            g *= 2;
        }
        let dst = VReg(next);
        next += 1;
        insts.push(MInst::AndImm {
            dst,
            src: cur,
            imm: (1u64 << lanes) - 1,
        });
        insts.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: dst,
            size: OpSize::S64,
        });
        insts.push(MInst::Return);

        let mut func = make_func(insts, next);
        fold_swar_stride_pack_to_pext(&mut func);

        let expected_mask =
            (0..lanes).fold(0u64, |acc, i| acc | (1u64 << (i * stride))) << pre_shift;
        let pext = func.blocks[0].insts.iter().find_map(|inst| match *inst {
            MInst::Pext { dst: d, src, mask } if d == dst => Some((src, mask)),
            _ => None,
        });
        let (src, mask_vreg) =
            pext.unwrap_or_else(|| panic!("expected Pext for lanes={lanes} stride={stride}"));
        assert_eq!(src, VReg(0));
        let mask_val = func.blocks[0].insts.iter().find_map(|inst| match *inst {
            MInst::LoadImm { dst, value } if dst == mask_vreg => Some(value),
            _ => None,
        });
        assert_eq!(mask_val, Some(expected_mask));
    }
}

#[test]
fn swar_stride_pack_rejects_mismatched_stage_mask() {
    let insts = vec![
        MInst::Load {
            dst: VReg(0),
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        },
        MInst::AndImm {
            dst: VReg(1),
            src: VReg(0),
            imm: 0x5555_5554, // bit 0 missing
        },
        MInst::ShrImm {
            dst: VReg(2),
            src: VReg(1),
            imm: 1,
        },
        MInst::Or {
            dst: VReg(3),
            lhs: VReg(1),
            rhs: VReg(2),
        },
        MInst::AndImm {
            dst: VReg(4),
            src: VReg(3),
            imm: 0x0000_0033,
        },
        MInst::ShrImm {
            dst: VReg(5),
            src: VReg(4),
            imm: 2,
        },
        MInst::Or {
            dst: VReg(6),
            lhs: VReg(4),
            rhs: VReg(5),
        },
        MInst::AndImm {
            dst: VReg(7),
            src: VReg(6),
            imm: 0xf,
        },
        MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: VReg(7),
            size: OpSize::S64,
        },
        MInst::Return,
    ];
    let mut func = make_func(insts, 8);
    fold_swar_stride_pack_to_pext(&mut func);
    assert!(
        !func.blocks[0]
            .insts
            .iter()
            .any(|inst| matches!(inst, MInst::Pext { .. })),
        "mismatched mask must not fold to Pext"
    );
}

#[test]
fn folds_unmasked_swar_stride_pack_feeding_narrow_store_and_rejects_wide_store() {
    let build = |store_size: OpSize| {
        let lanes = 16usize;
        let stride = 2usize;
        let mut insts = vec![MInst::Load {
            dst: VReg(0),
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        }];
        let mut next = 1u32;
        let mut cur = VReg(0);
        let mut g = 1usize;
        while g < lanes {
            let active = (0..lanes).fold(0u64, |acc, i| {
                acc | (1u64 << ((i / g) * g * stride + i % g))
            });
            let masked = VReg(next);
            next += 1;
            insts.push(MInst::AndImm {
                dst: masked,
                src: cur,
                imm: active,
            });
            let shifted = VReg(next);
            next += 1;
            insts.push(MInst::ShrImm {
                dst: shifted,
                src: masked,
                imm: (g * (stride - 1)) as u8,
            });
            let combined = VReg(next);
            next += 1;
            insts.push(MInst::Or {
                dst: combined,
                lhs: masked,
                rhs: shifted,
            });
            cur = combined;
            g *= 2;
        }
        insts.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: cur,
            size: store_size,
        });
        insts.push(MInst::Return);
        (make_func(insts, next), cur)
    };

    let (mut narrow_func, narrow_dst) = build(OpSize::S16);
    fold_swar_stride_pack_to_pext(&mut narrow_func);
    assert!(
        narrow_func.blocks[0].insts.iter().any(
            |inst| matches!(*inst, MInst::Pext { dst, src: VReg(0), .. } if dst == narrow_dst)
        ),
        "16-bit store only observes low 16 bits and should fold to Pext"
    );

    let (mut wide_func, _) = build(OpSize::S32);
    fold_swar_stride_pack_to_pext(&mut wide_func);
    assert!(
        !wide_func.blocks[0]
            .insts
            .iter()
            .any(|inst| matches!(inst, MInst::Pext { .. })),
        "32-bit store observes stale upper bits of the unmasked SWAR result and must not fold"
    );
}

#[test]
fn pext_and_pdep_known_bits_eliminate_redundant_masks() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 0,
                size: OpSize::S64,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 0x5555_5555,
            },
            MInst::Pext {
                dst: VReg(2),
                src: VReg(0),
                mask: VReg(1),
            },
            MInst::AndImm {
                dst: VReg(3),
                src: VReg(2),
                imm: 0xffff,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 8,
                src: VReg(3),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        4,
    );
    redundant_mask_eliminate(&mut func);
    assert!(
        !func.blocks[0]
            .insts
            .iter()
            .any(|inst| matches!(inst, MInst::AndImm { .. })),
        "0xffff mask after 16-bit PEXT mask should be eliminated"
    );
}

fn extract_chain() -> MFunction {
    make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            },
            MInst::ShrImm {
                dst: VReg(1),
                src: VReg(0),
                imm: 2,
            },
            MInst::AndImm {
                dst: VReg(2),
                src: VReg(1),
                imm: 0xf,
            },
            MInst::ShrImm {
                dst: VReg(3),
                src: VReg(0),
                imm: 8,
            },
            MInst::AndImm {
                dst: VReg(4),
                src: VReg(3),
                imm: 0xf,
            },
            MInst::ShlImm {
                dst: VReg(5),
                src: VReg(4),
                imm: 4,
            },
            MInst::Or {
                dst: VReg(6),
                lhs: VReg(2),
                rhs: VReg(5),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(6),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        7,
    )
}

#[test]
fn folds_chunk_extract_chain_to_pext() {
    if !crate::native::features::X86Features::detect().bmi2() {
        return;
    }

    let mut func = extract_chain();
    optimize(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(
        insts.iter().any(|inst| matches!(
            inst,
            MInst::Pext {
                dst: VReg(6),
                src: VReg(0),
                ..
            }
        )),
        "{insts:#?}"
    );
}

#[test]
fn folds_dynamic_bit_toggle_insert_to_xor() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 1,
            },
            MInst::Load {
                dst: VReg(2),
                base: BaseReg::SimState,
                offset: 16,
                size: OpSize::S8,
            },
            MInst::Shl {
                dst: VReg(3),
                lhs: VReg(1),
                rhs: VReg(2),
            },
            MInst::BitNot {
                dst: VReg(4),
                src: VReg(3),
            },
            MInst::And {
                dst: VReg(5),
                lhs: VReg(0),
                rhs: VReg(4),
            },
            MInst::Shr {
                dst: VReg(6),
                lhs: VReg(0),
                rhs: VReg(2),
            },
            MInst::And {
                dst: VReg(7),
                lhs: VReg(6),
                rhs: VReg(1),
            },
            MInst::Xor {
                dst: VReg(8),
                lhs: VReg(7),
                rhs: VReg(1),
            },
            MInst::Shl {
                dst: VReg(9),
                lhs: VReg(8),
                rhs: VReg(2),
            },
            MInst::Or {
                dst: VReg(10),
                lhs: VReg(5),
                rhs: VReg(9),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(10),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        11,
    );

    optimize(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(
        insts.iter().any(|inst| matches!(
            inst,
            MInst::Xor {
                dst: VReg(10),
                lhs: VReg(0),
                rhs: VReg(3),
            } | MInst::Xor {
                dst: VReg(10),
                lhs: VReg(3),
                rhs: VReg(0),
            }
        )),
        "{insts:#?}"
    );
}

#[test]
fn does_not_fold_add_tree_with_duplicate_bit() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 8,
                size: OpSize::S64,
            },
            MInst::ShrImm {
                dst: VReg(1),
                src: VReg(0),
                imm: 0,
            },
            MInst::AndImm {
                dst: VReg(2),
                src: VReg(1),
                imm: 1,
            },
            MInst::ShrImm {
                dst: VReg(3),
                src: VReg(0),
                imm: 0,
            },
            MInst::AndImm {
                dst: VReg(4),
                src: VReg(3),
                imm: 1,
            },
            MInst::ShrImm {
                dst: VReg(5),
                src: VReg(0),
                imm: 2,
            },
            MInst::AndImm {
                dst: VReg(6),
                src: VReg(5),
                imm: 1,
            },
            MInst::Add {
                dst: VReg(7),
                lhs: VReg(2),
                rhs: VReg(4),
            },
            MInst::Add {
                dst: VReg(8),
                lhs: VReg(7),
                rhs: VReg(6),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(8),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        9,
    );

    optimize(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(!insts.iter().any(|inst| matches!(
        inst,
        MInst::Popcnt {
            dst: VReg(8),
            src: _
        }
    )));
}

// Exercise the MIR pass on hosts without BMI2 as well. Read the entire output
// word, including any non-parity bits left by a shift.
fn evaluate_bits(func: &MFunction, input: u64) -> u64 {
    let mut regs = vec![0_u64; func.vregs.count() as usize];
    for inst in &func.blocks[0].insts {
        let get = |v: VReg| regs[v.0 as usize];
        let value = match *inst {
            MInst::Load { .. } => input,
            MInst::LoadImm { value, .. } => value,
            MInst::Mov { src, .. } => get(src),
            MInst::ShrImm { src, imm, .. } => get(src) >> imm,
            MInst::ShlImm { src, imm, .. } => get(src) << imm,
            MInst::Or { lhs, rhs, .. } => get(lhs) | get(rhs),
            MInst::AndImm { src, imm, .. } => get(src) & imm,
            MInst::And { lhs, rhs, .. } => get(lhs) & get(rhs),
            MInst::Add { lhs, rhs, .. } => get(lhs).wrapping_add(get(rhs)),
            MInst::Xor { lhs, rhs, .. } => get(lhs) ^ get(rhs),
            MInst::Pdep { src, mask, .. } => {
                let mut unpacked = 0;
                let mut value = get(src);
                for bit in 0..64 {
                    if (get(mask) >> bit) & 1 != 0 {
                        unpacked |= (value & 1) << bit;
                        value >>= 1;
                    }
                }
                unpacked
            }
            MInst::Pext { src, mask, .. } => {
                let mut packed = 0;
                for bit in (0..64).rev() {
                    if (get(mask) >> bit) & 1 != 0 {
                        packed = (packed << 1) | ((get(src) >> bit) & 1);
                    }
                }
                packed
            }
            MInst::Popcnt { src, .. } => u64::from(get(src).count_ones()),
            MInst::Store { src, .. } => return get(src),
            _ => panic!("unexpected instruction {inst:?}"),
        };
        regs[inst.def().unwrap().0 as usize] = value;
    }
    panic!("missing result store")
}

fn reduction_tree(taps: [u8; 3], xor: bool, masked: bool) -> MFunction {
    let mut insts = vec![MInst::Load {
        dst: VReg(0),
        base: BaseReg::SimState,
        offset: 8,
        size: OpSize::S64,
    }];
    let mut operands = Vec::new();
    for imm in taps {
        let src = VReg(insts.len() as u32);
        insts.push(MInst::ShrImm {
            dst: src,
            src: VReg(0),
            imm,
        });
        if masked {
            let dst = VReg(src.0 + 1);
            insts.push(MInst::AndImm { dst, src, imm: 1 });
            operands.push(dst);
        } else {
            operands.push(src);
        }
    }
    let mut lhs = operands[0];
    for rhs in operands.into_iter().skip(1) {
        let dst = VReg(insts.len() as u32);
        insts.push(if xor {
            MInst::Xor { dst, lhs, rhs }
        } else {
            MInst::Add { dst, lhs, rhs }
        });
        lhs = dst;
    }
    insts.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 0,
        src: lhs,
        size: OpSize::S64,
    });
    insts.push(MInst::Return);
    make_func(insts, lhs.0 + 1)
}

fn check_transform(mut func: MFunction, pass: fn(&mut MFunction)) -> MFunction {
    func.verify_result().unwrap();
    let inputs = [
        1,
        8,
        1 << 32,
        1 << 40,
        1 << 63,
        0xaa55_1234_5678_9abc,
        u64::MAX,
    ];
    let expected = inputs.map(|input| evaluate_bits(&func, input));
    pass(&mut func);
    func.verify_result().unwrap();
    for (input, value) in inputs.into_iter().zip(expected) {
        assert_eq!(evaluate_bits(&func, input), value, "input {input:#x}");
    }
    func
}

#[test]
fn reduction_popcnt_masks_unselected_high_bits() {
    let func = check_transform(
        reduction_tree([0, 1, 2], false, true),
        fold_add_chain_to_popcnt,
    );
    assert!(
        func.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, MInst::Popcnt { .. }))
    );
}

#[test]
fn reduction_popcnt_encodes_wide_masks() {
    let func = check_transform(
        reduction_tree([1, 40, 63], false, true),
        fold_add_chain_to_popcnt,
    );
    assert!(
        func.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, MInst::Popcnt { .. }))
    );
}

#[test]
fn reduction_xor_cancels_repeated_taps() {
    check_transform(
        reduction_tree([0, 0, 2], true, true),
        fold_xor_chain_to_pext,
    );
    let func = check_transform(
        reduction_tree([1, 40, 63], true, true),
        fold_xor_chain_to_pext,
    );
    assert!(
        func.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, MInst::Pext { .. }))
    );
}

#[test]
fn reduction_xor_preserves_unmasked_shift_results() {
    check_transform(
        reduction_tree([0, 1, 2], true, false),
        fold_xor_chain_to_pext,
    );
}

#[test]
fn reduction_reserves_all_helpers_before_allocating() {
    for parity in [false, true] {
        let mut func = reduction_tree([1, 40, 63], parity, true);
        let next = u32::MAX - if parity { 2 } else { 1 };
        func.vregs.set_next_for_test(next);
        if parity {
            fold_xor_chain_to_pext(&mut func);
        } else {
            fold_add_chain_to_popcnt(&mut func);
        }
        assert_eq!(func.vregs.count(), next);
        assert_eq!(func.spill_descs.len(), 9);
    }
}

#[test]
fn reduction_bounds_work_for_shared_parity_trees() {
    let mut func = reduction_tree([0, 1, 2], true, true);
    let block = &mut func.blocks[0];
    let mut end = block.insts.split_off(block.insts.len() - 2);
    let MInst::Store { src: output, .. } = &mut end[0] else {
        panic!("missing store");
    };
    let mut src = *output;
    for _ in 0..80 {
        let dst = func.vregs.alloc();
        func.spill_descs.push(SpillDesc::transient());
        block.insts.push(MInst::Xor {
            dst,
            lhs: src,
            rhs: src,
        });
        src = dst;
    }
    *output = src;
    block.insts.extend(end);
    check_transform(func, fold_xor_chain_to_pext);
}

#[test]
fn permutations_preserve_chunks_without_host_bmi2() {
    let dep = check_transform(deposit_chain(), fold_deposit_chain_to_pdep);
    let ext = check_transform(extract_chain(), fold_extract_chain_to_pext);
    assert!(
        dep.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, MInst::Pdep { .. }))
    );
    assert!(
        ext.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, MInst::Pext { .. }))
    );
    check_transform(
        byte_enable_spread(OpSize::S64),
        fold_byte_enable_spread_to_pdep,
    );
}

#[test]
fn permutations_keep_chunks_without_a_mask_register() {
    let mut dep = deposit_chain();
    let mut ext = extract_chain();
    for func in [&mut dep, &mut ext] {
        func.vregs.set_next_for_test(u32::MAX);
    }
    fold_deposit_chain_to_pdep(&mut dep);
    fold_extract_chain_to_pext(&mut ext);
    for func in [dep, ext] {
        assert!(matches!(func.blocks[0].insts[6], MInst::Or { .. }));
        assert_eq!(func.spill_descs.len(), 7);
    }
}

#[test]
fn permutations_bound_deep_and_shared_inputs() {
    let mut insts = vec![MInst::Load {
        dst: VReg(0),
        base: BaseReg::SimState,
        offset: 8,
        size: OpSize::S64,
    }];
    for n in 1..=16384 {
        insts.push(MInst::Mov {
            dst: VReg(n),
            src: VReg(n - 1),
        });
    }
    for n in 16385..=16464 {
        insts.push(MInst::Or {
            dst: VReg(n),
            lhs: VReg(n - 1),
            rhs: VReg(n - 1),
        });
    }
    insts.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 0,
        src: VReg(16464),
        size: OpSize::S64,
    });
    insts.push(MInst::Return);
    let func = check_transform(make_func(insts, 16465), fold_deposit_chain_to_pdep);
    check_transform(func, fold_extract_chain_to_pext);
}
