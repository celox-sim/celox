use super::*;
use crate::native::{emit, jit_mem::JitCode, mir_legalize, regalloc};

fn conjunction(shared: bool) -> MFunction {
    let mut vregs = VRegAllocator::new();
    for _ in 0..12 {
        vregs.alloc();
    }
    let mut function = MFunction::new(vregs, vec![SpillDesc::transient(); 12]);
    let mut block = MBlock::new(BlockId(0));
    for index in 0..4 {
        block.push(MInst::Load {
            dst: VReg(index),
            base: BaseReg::SimState,
            offset: index as i32 * 8,
            size: OpSize::S64,
        });
    }
    for index in 0..3 {
        block.push(MInst::CmpImm {
            dst: VReg(4 + index),
            lhs: VReg(index),
            imm: 0,
            kind: CmpKind::Eq,
        });
    }
    block.push(MInst::And {
        dst: VReg(7),
        lhs: VReg(4),
        rhs: VReg(3),
    });
    block.push(MInst::And32 {
        dst: VReg(8),
        lhs: VReg(7),
        rhs: VReg(5),
    });
    block.push(MInst::And {
        dst: VReg(9),
        lhs: VReg(8),
        rhs: VReg(6),
    });
    block.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 32,
        src: VReg(9),
        size: OpSize::S64,
    });
    if shared {
        block.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 40,
            src: VReg(5),
            size: OpSize::S64,
        });
    }
    block.push(MInst::Return);
    function.push_block(block);
    function
}

fn compile(mut function: MFunction) -> (JitCode, usize) {
    mir_legalize::legalize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let code = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    (
        JitCode::new(&code.code).unwrap(),
        code.required_state_size.max(48) as usize,
    )
}

#[test]
fn branch_differences_keep_observable_bits_and_wide_operands() {
    for size in [OpSize::S32, OpSize::S64] {
        for observe_tree in [false, true] {
            let mut regs = VRegAllocator::new();
            let [a, b, c, diff, nonzero, tree] = std::array::from_fn(|_| regs.alloc());
            let mut function = MFunction::new(regs, vec![SpillDesc::transient(); 6]);
            let mut block = MBlock::new(BlockId(0));
            for (dst, offset) in [(a, 0), (b, 8), (c, 16)] {
                block.push(MInst::Load {
                    dst,
                    base: BaseReg::SimState,
                    offset,
                    size,
                });
            }
            block.push(MInst::Cmp {
                dst: diff,
                lhs: a,
                rhs: b,
                kind: CmpKind::Ne,
            });
            block.push(MInst::CmpImm {
                dst: nonzero,
                lhs: c,
                imm: 0,
                kind: CmpKind::Ne,
            });
            block.push(MInst::Or32 {
                dst: tree,
                lhs: diff,
                rhs: nonzero,
            });
            if observe_tree {
                block.push(MInst::Store {
                    base: BaseReg::SimState,
                    offset: 32,
                    src: tree,
                    size: OpSize::S64,
                });
            }
            block.push(MInst::Branch {
                cond: tree,
                true_bb: BlockId(1),
                false_bb: BlockId(2),
            });
            function.push_block(block);
            for (id, status) in [(1, 1), (2, 0)] {
                let mut arm = MBlock::new(BlockId(id));
                arm.push(MInst::ReturnError { code: status });
                function.push_block(arm);
            }
            fold_branch_differences(&mut function);
            let replaced = size == OpSize::S32 && !observe_tree;
            assert_eq!(
                function.blocks[0]
                    .insts
                    .iter()
                    .any(|i| matches!(i, MInst::Xor32 { .. })),
                replaced
            );
            assert_eq!(
                function.blocks[0]
                    .insts
                    .iter()
                    .any(|i| matches!(i, MInst::Mov { .. })),
                replaced
            );
            let (code, bytes) = compile(function);
            for (lhs, rhs, third) in [
                (3u64, 3u64, 0u64),
                (16, 1, 0),
                (0, 0, 8),
                (1 << 39, 0, 0),
                (0, 0, 1 << 41),
            ] {
                let mut state = vec![0; bytes];
                for (offset, value) in [(0, lhs), (8, rhs), (16, third)] {
                    state[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
                }
                let mask = if size == OpSize::S32 {
                    u64::from(u32::MAX)
                } else {
                    u64::MAX
                };
                let expected = u8::from((lhs ^ rhs | third) & mask != 0);
                assert_eq!(unsafe { code.call(&mut state) }, i64::from(expected));
                if observe_tree {
                    assert_eq!(&state[32..40], &u64::from(expected).to_le_bytes());
                }
            }
        }
    }
}

#[test]
fn balanced_reductions_consume_interleaved_inputs_without_retaining_all_leaves() {
    fn peak_live(block: &MBlock) -> usize {
        let mut live = HashSet::default();
        let mut peak = 0;
        for inst in block.insts.iter().rev() {
            if let Some(dst) = inst.def() {
                live.remove(&dst);
            }
            live.extend(inst.uses());
            peak = peak.max(live.len());
        }
        peak
    }
    fn depth(block: &MBlock, result: VReg) -> usize {
        let mut depths = HashMap::default();
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                let inputs = inst.uses().iter().map(|v| depths[v]).max().unwrap_or(0);
                let reduction = matches!(
                    inst,
                    MInst::And { .. } | MInst::And32 { .. } | MInst::Or { .. } | MInst::Or32 { .. }
                );
                depths.insert(dst, inputs + usize::from(reduction));
            }
        }
        depths[&result]
    }
    for count in [64usize, 257] {
        for is_and in [false, true] {
            for word32 in [false, true] {
                for reversed in [false, true] {
                    let mut vregs = VRegAllocator::new();
                    for _ in 0..count * 2 + 2 {
                        vregs.alloc();
                    }
                    let mut function =
                        MFunction::new(vregs, vec![SpillDesc::transient(); count * 2 + 2]);
                    let mut block = MBlock::new(BlockId(0));
                    block.push(MInst::LoadImm {
                        dst: VReg(0),
                        value: 0,
                    });
                    let mut result = VReg(1);
                    for index in 0..count {
                        let input = VReg(index as u32 + 1);
                        block.push(MInst::Load {
                            dst: input,
                            base: BaseReg::SimState,
                            offset: index as i32 * 8,
                            size: OpSize::S64,
                        });
                        // Leaves are captured values: moving a load past
                        // this overwrite would change the reduction.
                        block.push(MInst::Store {
                            base: BaseReg::SimState,
                            offset: index as i32 * 8,
                            src: VReg(0),
                            size: OpSize::S64,
                        });
                        if index != 0 {
                            let dst = VReg((count + index + 1) as u32);
                            let (lhs, rhs) = if reversed {
                                (input, result)
                            } else {
                                (result, input)
                            };
                            block.push(match (is_and, word32) {
                                (false, false) => MInst::Or { dst, lhs, rhs },
                                (false, true) => MInst::Or32 { dst, lhs, rhs },
                                (true, false) => MInst::And { dst, lhs, rhs },
                                (true, true) => MInst::And32 { dst, lhs, rhs },
                            });
                            result = dst;
                        }
                    }
                    block.push(MInst::Store {
                        base: BaseReg::SimState,
                        offset: count as i32 * 8,
                        src: result,
                        size: OpSize::S64,
                    });
                    block.push(MInst::Return);
                    function.push_block(block);
                    let mut optimized = function.clone();
                    balance_private_bitwise_trees(&mut optimized);
                    copy_propagate(&mut optimized);
                    dead_code_eliminate(&mut optimized);
                    optimized.verify();
                    let bound = count.next_power_of_two().ilog2() as usize;
                    assert!(peak_live(&optimized.blocks[0]) <= bound + 3);
                    let MInst::Store { src, .. } =
                        optimized.blocks[0].insts[optimized.blocks[0].insts.len() - 2]
                    else {
                        panic!("reduction output store");
                    };
                    assert_eq!(depth(&function.blocks[0], result), count - 1);
                    assert!(depth(&optimized.blocks[0], src) <= bound);
                    let (before, before_size) = compile(function);
                    let (after, after_size) = compile(optimized);
                    for bit in [0, 31, 32, 63] {
                        let mut left = vec![0xa5; before_size.max(after_size)];
                        let value = if is_and { !(1u64 << bit) } else { 1u64 << bit };
                        for index in 0..count {
                            let lane = if index == count / 2 {
                                value
                            } else if is_and {
                                u64::MAX
                            } else {
                                0
                            };
                            left[index * 8..index * 8 + 8].copy_from_slice(&lane.to_le_bytes());
                        }
                        let mut right = left.clone();
                        assert_eq!(unsafe { before.call(&mut left) }, 0);
                        assert_eq!(unsafe { after.call(&mut right) }, 0);
                        assert_eq!(&left[..count * 8 + 8], &right[..count * 8 + 8]);
                        let expected = if word32 {
                            value & u64::from(u32::MAX)
                        } else {
                            value
                        };
                        assert_eq!(&right[count * 8..count * 8 + 8], &expected.to_le_bytes());
                    }
                }
            }
        }
    }
}

#[test]
fn balanced_bitwise_trees_preserve_width_complements_and_shared_values() {
    for count in [5usize, 6, 7, 12, 33] {
        for is_and in [false, true] {
            for word32 in [false, true] {
                for complement in 0..3 {
                    for shared in [false, true] {
                        let mut vregs = VRegAllocator::new();
                        for _ in 0..count * 3 {
                            vregs.alloc();
                        }
                        let mut function =
                            MFunction::new(vregs, vec![SpillDesc::transient(); count * 3]);
                        let mut block = MBlock::new(BlockId(0));
                        let negated =
                            |i: usize| complement == 2 || (complement == 1 && !i.is_multiple_of(3));
                        let mut leaves = Vec::new();
                        for index in 0..count {
                            let input = VReg(index as u32);
                            block.push(MInst::Load {
                                dst: input,
                                base: BaseReg::SimState,
                                offset: index as i32 * 8,
                                size: OpSize::S64,
                            });
                            leaves.push(if negated(index) {
                                let dst = VReg((count + index) as u32);
                                block.push(MInst::BitNot { dst, src: input });
                                dst
                            } else {
                                input
                            });
                        }
                        let mut result = leaves[0];
                        for (index, &rhs) in leaves.iter().enumerate().skip(1) {
                            let dst = VReg((count * 2 + index) as u32);
                            let lhs = result;
                            block.push(match (is_and, word32) {
                                (false, false) => MInst::Or { dst, lhs, rhs },
                                (false, true) => MInst::Or32 { dst, lhs, rhs },
                                (true, false) => MInst::And { dst, lhs, rhs },
                                (true, true) => MInst::And32 { dst, lhs, rhs },
                            });
                            if shared && index == 2 {
                                block.push(MInst::Store {
                                    base: BaseReg::SimState,
                                    offset: (count * 8 + 8) as i32,
                                    src: dst,
                                    size: OpSize::S64,
                                });
                            }
                            result = dst;
                        }
                        block.push(MInst::Store {
                            base: BaseReg::SimState,
                            offset: count as i32 * 8,
                            src: result,
                            size: OpSize::S64,
                        });
                        block.push(MInst::Return);
                        function.push_block(block);
                        let mut optimized = function.clone();
                        balance_private_bitwise_trees(&mut optimized);
                        copy_propagate(&mut optimized);
                        dead_code_eliminate(&mut optimized);
                        optimized.verify();
                        let (before, before_size) = compile(function);
                        let (after, after_size) = compile(optimized);
                        for sample in 0..128 {
                            let mut left = vec![0xa5u8; before_size.max(after_size)];
                            let mut expected = if is_and { u64::MAX } else { 0 };
                            for lane in 0..count {
                                let value = if lane == sample % count {
                                    if sample < 64 {
                                        1u64 << sample
                                    } else {
                                        !(1u64 << (sample - 64))
                                    }
                                } else if is_and {
                                    u64::MAX
                                } else {
                                    0
                                };
                                expected = if is_and {
                                    expected & value
                                } else {
                                    expected | value
                                };
                                let input = if negated(lane) { !value } else { value };
                                left[lane * 8..lane * 8 + 8].copy_from_slice(&input.to_le_bytes());
                            }
                            if word32 {
                                expected &= u64::from(u32::MAX);
                            }
                            let mut right = left.clone();
                            assert_eq!(unsafe { before.call(&mut left) }, 0);
                            assert_eq!(unsafe { after.call(&mut right) }, 0);
                            assert_eq!(
                                &left[..count * 8 + 16],
                                &right[..count * 8 + 16],
                                "count={count} and={is_and} word32={word32} complement={complement} shared={shared} sample={sample}"
                            );
                            assert_eq!(
                                u64::from_le_bytes(
                                    right[count * 8..count * 8 + 8].try_into().unwrap()
                                ),
                                expected
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn zero_conjunctions_preserve_arbitrary_bits_and_shared_comparisons() {
    for shared in [false, true] {
        let original = conjunction(shared);
        let mut optimized = original.clone();
        fold_zero_conjunctions(&mut optimized);
        dead_code_eliminate(&mut optimized);
        optimized.verify();
        let compares = optimized
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .filter(|inst| matches!(inst, MInst::CmpImm { .. }))
            .count();
        assert_eq!(compares, if shared { 2 } else { 1 });
        let (before, before_size) = compile(original);
        let (after, after_size) = compile(optimized);
        let values = [0u64, 1, 2, 3, 1 << 32, 1 << 63, u64::MAX];
        for a in values {
            for b in values {
                for c in values {
                    for guard in values {
                        let mut left = vec![0u8; before_size.max(after_size)];
                        for (index, value) in [a, b, c, guard].into_iter().enumerate() {
                            left[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
                        }
                        let mut right = left.clone();
                        assert_eq!(unsafe { before.call(&mut left) }, 0);
                        assert_eq!(unsafe { after.call(&mut right) }, 0);
                        assert_eq!(
                            &left[32..48],
                            &right[32..48],
                            "{a:#x}, {b:#x}, {c:#x}, {guard:#x}"
                        );
                        assert_eq!(
                            u64::from_le_bytes(right[32..40].try_into().unwrap()),
                            u64::from(a == 0 && b == 0 && c == 0) & guard
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn masked_selects_preserve_condition_truth_and_truncated_masks() {
    for word32 in [false, true] {
        for normalized in [false, true] {
            for mask in [0x3ff, 0x3fff_ffff_ffff_ffff, u64::MAX] {
                for bounded in [false, true] {
                    let mut vregs = VRegAllocator::new();
                    for _ in 0..14 {
                        vregs.alloc();
                    }
                    let mut original = MFunction::new(vregs, vec![SpillDesc::transient(); 14]);
                    let mut block = MBlock::new(BlockId(0));
                    for index in 0..3 {
                        block.push(MInst::Load {
                            dst: VReg(index),
                            base: BaseReg::SimState,
                            offset: index as i32 * 8,
                            size: OpSize::S64,
                        });
                    }
                    block.push(MInst::LoadImm {
                        dst: VReg(3),
                        value: 0,
                    });
                    block.push(MInst::LoadImm {
                        dst: VReg(4),
                        value: mask,
                    });
                    block.push(if normalized {
                        MInst::AndImm {
                            dst: VReg(5),
                            src: VReg(0),
                            imm: 1,
                        }
                    } else {
                        MInst::Mov {
                            dst: VReg(5),
                            src: VReg(0),
                        }
                    });
                    for (dst, src) in [(VReg(6), VReg(1)), (VReg(7), VReg(2))] {
                        block.push(if bounded {
                            MInst::And {
                                dst,
                                lhs: src,
                                rhs: VReg(4),
                            }
                        } else {
                            MInst::Mov { dst, src }
                        });
                    }
                    block.push(MInst::Sub {
                        dst: VReg(8),
                        lhs: VReg(3),
                        rhs: VReg(5),
                    });
                    block.push(MInst::And {
                        dst: VReg(9),
                        lhs: VReg(8),
                        rhs: VReg(4),
                    });
                    block.push(MInst::Xor {
                        dst: VReg(10),
                        lhs: VReg(6),
                        rhs: VReg(7),
                    });
                    block.push(MInst::And {
                        dst: VReg(11),
                        lhs: VReg(10),
                        rhs: VReg(9),
                    });
                    block.push(if word32 {
                        MInst::Xor32 {
                            dst: VReg(12),
                            lhs: VReg(7),
                            rhs: VReg(11),
                        }
                    } else {
                        MInst::Xor {
                            dst: VReg(12),
                            lhs: VReg(7),
                            rhs: VReg(11),
                        }
                    });
                    block.push(MInst::Store {
                        base: BaseReg::SimState,
                        offset: 32,
                        src: VReg(12),
                        size: OpSize::S64,
                    });
                    // The mask is also observed: folding must preserve shared producers.
                    block.push(MInst::Store {
                        base: BaseReg::SimState,
                        offset: 40,
                        src: VReg(9),
                        size: OpSize::S64,
                    });
                    block.push(MInst::Return);
                    original.push_block(block);
                    let mut optimized = original.clone();
                    fold_masked_selects(&mut optimized);
                    dead_code_eliminate(&mut optimized);
                    optimized.verify();
                    let expected_fold = normalized
                        && (bounded
                            || mask == u64::MAX
                            || (word32 && mask & u64::from(u32::MAX) == u64::from(u32::MAX)));
                    assert_eq!(
                        optimized.blocks[0]
                            .insts
                            .iter()
                            .any(|inst| matches!(inst, MInst::Select { .. })),
                        expected_fold
                    );
                    if expected_fold && word32 {
                        check_exhaustion(&original, 1, plan_masked_selects);
                    }
                    let (before, before_size) = compile(original);
                    let (after, after_size) = compile(optimized);
                    let values = [0u64, 1, 2, 3, 1 << 31, 1 << 32, 1 << 63, u64::MAX];
                    for a in values {
                        for b in values {
                            for condition in values {
                                let mut left = vec![0u8; before_size.max(after_size)];
                                for (index, value) in [condition, a, b].into_iter().enumerate() {
                                    left[index * 8..index * 8 + 8]
                                        .copy_from_slice(&value.to_le_bytes());
                                }
                                let mut right = left.clone();
                                assert_eq!(unsafe { before.call(&mut left) }, 0);
                                assert_eq!(unsafe { after.call(&mut right) }, 0);
                                assert_eq!(
                                    &left[32..48],
                                    &right[32..48],
                                    "word32={word32}, normalized={normalized}, mask={mask:#x}, bounded={bounded}, condition={condition:#x}, a={a:#x}, b={b:#x}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn zero_conjunctions_preserve_shifted_and_truncated_fields() {
    for (left_shift, right_shift, mask) in [
        (0, 0, u64::MAX),
        (3, 9, 0x1fff_ffff),
        (31, 32, 0x8000_0000_ffff_0000),
        (32, 1, 0xffff_ffff),
        (63, 63, u64::MAX),
    ] {
        let mut vregs = VRegAllocator::new();
        for _ in 0..15 {
            vregs.alloc();
        }
        let mut original = MFunction::new(vregs, vec![SpillDesc::transient(); 15]);
        let mut block = MBlock::new(BlockId(0));
        block.push(MInst::Load {
            dst: VReg(0),
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        });
        block.push(MInst::Load {
            dst: VReg(1),
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S64,
        });
        block.push(MInst::LoadImm {
            dst: VReg(2),
            value: mask,
        });
        block.push(MInst::ShlImm {
            dst: VReg(3),
            src: VReg(0),
            imm: left_shift,
        });
        block.push(MInst::And32 {
            dst: VReg(4),
            lhs: VReg(3),
            rhs: VReg(2),
        });
        block.push(MInst::ShrImm {
            dst: VReg(5),
            src: VReg(0),
            imm: right_shift,
        });
        block.push(MInst::And {
            dst: VReg(6),
            lhs: VReg(5),
            rhs: VReg(2),
        });
        block.push(MInst::Mov32 {
            dst: VReg(7),
            src: VReg(0),
        });
        block.push(MInst::AndImm32 {
            dst: VReg(8),
            src: VReg(7),
            imm: 0x8000_0000,
        });
        for (dst, lhs) in [(9, 4), (10, 6), (11, 8)] {
            block.push(MInst::CmpImm {
                dst: VReg(dst),
                lhs: VReg(lhs),
                imm: 0,
                kind: CmpKind::Eq,
            });
        }
        block.push(MInst::And {
            dst: VReg(12),
            lhs: VReg(9),
            rhs: VReg(10),
        });
        block.push(MInst::And32 {
            dst: VReg(13),
            lhs: VReg(12),
            rhs: VReg(11),
        });
        block.push(MInst::And {
            dst: VReg(14),
            lhs: VReg(13),
            rhs: VReg(1),
        });
        block.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 32,
            src: VReg(14),
            size: OpSize::S64,
        });
        block.push(MInst::Return);
        original.push_block(block);
        let mut optimized = original.clone();
        fold_zero_conjunctions(&mut optimized);
        dead_code_eliminate(&mut optimized);
        optimized.verify();
        let (before, before_size) = compile(original);
        let (after, after_size) = compile(optimized);
        let inputs = [0u64, u64::MAX]
            .into_iter()
            .chain((0..64).flat_map(|bit| [1 << bit, !(1 << bit)]));
        for value in inputs {
            for guard in [0u64, 1, 2, u64::MAX] {
                let mut state = vec![0u8; before_size.max(after_size)];
                state[..8].copy_from_slice(&value.to_le_bytes());
                state[8..16].copy_from_slice(&guard.to_le_bytes());
                let mut actual = state.clone();
                assert_eq!(unsafe { before.call(&mut state) }, 0);
                assert_eq!(unsafe { after.call(&mut actual) }, 0);
                assert_eq!(
                    &state[32..40],
                    &actual[32..40],
                    "left={left_shift}, right={right_shift}, mask={mask:#x}, value={value:#x}, guard={guard:#x}"
                );
                let expected = u64::from(
                    ((value << left_shift) as u32 & mask as u32) == 0
                        && ((value >> right_shift) & mask) == 0
                        && value & 0x8000_0000 == 0,
                ) & guard;
                assert_eq!(
                    u64::from_le_bytes(actual[32..40].try_into().unwrap()),
                    expected
                );
            }
        }
    }
}

#[test]
fn inverted_conjunctions_preserve_boolean_and_wide_truth_values() {
    use crate::native::features::X86Features;
    if !std::arch::is_x86_feature_detected!("bmi1") {
        return;
    }
    for bounded in [false, true] {
        for shared in [false, true] {
            for bmi1 in [false, true] {
                let mut vregs = VRegAllocator::new();
                for _ in 0..7 {
                    vregs.alloc();
                }
                let mut original = MFunction::new(vregs, vec![SpillDesc::transient(); 7]);
                original.target_features = X86Features::for_test(false).with_bmi1(bmi1);
                let mut block = MBlock::new(BlockId(0));
                block.push(MInst::Load {
                    dst: VReg(0),
                    base: BaseReg::SimState,
                    offset: 0,
                    size: OpSize::S64,
                });
                block.push(MInst::Load {
                    dst: VReg(1),
                    base: BaseReg::SimState,
                    offset: 8,
                    size: OpSize::S64,
                });
                block.push(if bounded {
                    MInst::AndImm {
                        dst: VReg(2),
                        src: VReg(0),
                        imm: 1,
                    }
                } else {
                    MInst::Mov {
                        dst: VReg(2),
                        src: VReg(0),
                    }
                });
                block.push(MInst::AndImm {
                    dst: VReg(3),
                    src: VReg(1),
                    imm: 1,
                });
                block.push(MInst::CmpImm {
                    dst: VReg(4),
                    lhs: VReg(2),
                    imm: 0,
                    kind: CmpKind::Eq,
                });
                block.push(MInst::And {
                    dst: VReg(5),
                    lhs: VReg(3),
                    rhs: VReg(4),
                });
                block.push(MInst::Store {
                    base: BaseReg::SimState,
                    offset: 32,
                    src: VReg(5),
                    size: OpSize::S64,
                });
                if shared {
                    block.push(MInst::Store {
                        base: BaseReg::SimState,
                        offset: 40,
                        src: VReg(4),
                        size: OpSize::S64,
                    });
                }
                block.push(MInst::Return);
                original.push_block(block);
                let mut optimized = original.clone();
                fold_inverted_conjunctions(&mut optimized);
                dead_code_eliminate(&mut optimized);
                optimized.verify();
                assert_eq!(
                    optimized.blocks[0]
                        .insts
                        .iter()
                        .any(|inst| matches!(inst, MInst::BitNot { .. })),
                    bounded && !shared && bmi1
                );
                if bounded && !shared && bmi1 {
                    check_exhaustion(&original, 1, plan_inverted_conjunctions);
                }
                let (before, before_size) = compile(original);
                let (after, after_size) = compile(optimized);
                for a in [0u64, 1, 2, 3, 1 << 32, 1 << 63, u64::MAX] {
                    for b in [0u64, 1, 2, 3, 1 << 63, u64::MAX] {
                        let mut left = vec![0u8; before_size.max(after_size)];
                        left[..8].copy_from_slice(&a.to_le_bytes());
                        left[8..16].copy_from_slice(&b.to_le_bytes());
                        let mut right = left.clone();
                        assert_eq!(unsafe { before.call(&mut left) }, 0);
                        assert_eq!(unsafe { after.call(&mut right) }, 0);
                        assert_eq!(
                            &left[32..48],
                            &right[32..48],
                            "bounded={bounded}, shared={shared}, bmi1={bmi1}, a={a:#x}, b={b:#x}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn staged_boolean_rewrites_preserve_block_and_instruction_positions() {
    let imm = |value| MInst::LoadImm {
        dst: VReg(0),
        value,
    };
    let mut blocks: Vec<_> = (0..3)
        .map(|b| {
            let mut block = MBlock::new(BlockId(b));
            block.insts = (0..4).map(imm).collect();
            block
        })
        .collect();
    let untouched = blocks[1].insts.as_ptr();
    let mut edits = Rewrites::default();
    edits.at(0, 0).extend([imm(4), imm(5)]);
    edits.at(0, 1).push(imm(6));
    edits.at(2, 3).extend([imm(7), imm(8)]);
    edits.apply(&mut blocks);
    assert_eq!(blocks[1].insts.as_ptr(), untouched);
    for (block, expected) in
        blocks
            .iter()
            .zip([vec![4, 5, 6, 2, 3], vec![0, 1, 2, 3], vec![0, 1, 2, 7, 8]])
    {
        let values = block
            .insts
            .iter()
            .map(|inst| match *inst {
                MInst::LoadImm { value, .. } => value,
                _ => panic!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(values, expected);
    }
}

#[test]
fn one_bit_idioms_fold_not_and_neg_and_cmp_to_xor_imm_and_mov() {
    // Inputs at offsets 0 (raw 64-bit) and 8 (raw 64-bit).
    // Outputs:
    //   [16]: (~(a & 1)) & 1          -> XorImm32(b, 1)
    //   [24]: (-(a & 1)) & 1          -> Mov(b)
    //   [32]: (-a) & 1                -> AndImm32(a, 1) (wide source!)
    //   [40]: ((a & 1) != 0)          -> Mov(b)
    //   [48]: ((a & 1) == 0)          -> XorImm32(b, 1)
    //   [56]: (~a) & 1                -> stays BitNot + AndImm32 (a has bits above 0!)
    //   [64]: (a & 0x0000_00ff_0000_0000) >> 32 -> (a >> 32) & 0xff
    let mut vregs = VRegAllocator::new();
    let v: Vec<_> = (0..20).map(|_| vregs.alloc()).collect();
    let mut function = MFunction::new(vregs, vec![SpillDesc::transient(); 20]);
    let mut block = MBlock::new(BlockId(0));
    block.push(MInst::Load {
        dst: v[0],
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S64,
    });
    block.push(MInst::AndImm32 {
        dst: v[1],
        src: v[0],
        imm: 1,
    });
    // (~(a & 1)) & 1
    block.push(MInst::BitNot {
        dst: v[2],
        src: v[1],
    });
    block.push(MInst::AndImm32 {
        dst: v[3],
        src: v[2],
        imm: 1,
    });
    // (-(a & 1)) & 1
    block.push(MInst::Neg {
        dst: v[4],
        src: v[1],
    });
    block.push(MInst::AndImm32 {
        dst: v[5],
        src: v[4],
        imm: 1,
    });
    // (-a) & 1
    block.push(MInst::Neg {
        dst: v[6],
        src: v[0],
    });
    block.push(MInst::AndImm32 {
        dst: v[7],
        src: v[6],
        imm: 1,
    });
    // (a & 1) != 0
    block.push(MInst::CmpImm {
        dst: v[8],
        lhs: v[1],
        imm: 0,
        kind: CmpKind::Ne,
    });
    // (a & 1) == 0
    block.push(MInst::CmpImm {
        dst: v[9],
        lhs: v[1],
        imm: 0,
        kind: CmpKind::Eq,
    });
    // (~a) & 1 (must NOT turn into XorImm32(a, 1) because upper bits of a may be 1!)
    block.push(MInst::BitNot {
        dst: v[10],
        src: v[0],
    });
    block.push(MInst::AndImm32 {
        dst: v[11],
        src: v[10],
        imm: 1,
    });
    // (a & wide_mask) >> 32 and chained ((a & wide_mask) >> 32) >> 4
    block.push(MInst::LoadImm {
        dst: v[12],
        value: 0x0000_00ff_0000_0000,
    });
    block.push(MInst::And {
        dst: v[13],
        lhs: v[0],
        rhs: v[12],
    });
    block.push(MInst::ShrImm {
        dst: v[14],
        src: v[13],
        imm: 32,
    });
    block.push(MInst::ShrImm {
        dst: v[15],
        src: v[14],
        imm: 4,
    });
    for (i, &reg) in [v[3], v[5], v[7], v[8], v[9], v[11], v[14], v[15]]
        .iter()
        .enumerate()
    {
        block.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 16 + (i as i32) * 8,
            src: reg,
            size: OpSize::S64,
        });
    }
    block.push(MInst::Return);
    function.push_block(block);

    let mut optimized = function.clone();
    algebraic_simplify(&mut optimized);
    fold_one_bit_idioms(&mut optimized);
    copy_propagate(&mut optimized);
    dead_code_eliminate(&mut optimized);
    optimized.verify();

    let insts = &optimized.blocks[0].insts;
    assert!(
        insts
            .iter()
            .filter(|i| matches!(i, MInst::XorImm32 { imm: 1, .. }))
            .count()
            >= 2,
        "expected XorImm32 folds in {insts:?}"
    );
    assert!(
        !insts.iter().any(|i| matches!(i, MInst::Neg { .. })),
        "expected both Neg instructions to fold away: {insts:?}"
    );
    assert!(
        !insts.iter().any(|i| matches!(i, MInst::CmpImm { .. })),
        "expected 1-bit CmpImm instructions to fold away: {insts:?}"
    );
    assert!(
        !insts.iter().any(|i| matches!(
            i,
            MInst::LoadImm {
                value: 0x0000_00ff_0000_0000,
                ..
            }
        )),
        "expected wide mask constant to fold away: {insts:?}"
    );

    let (before, before_size) = compile(function);
    let (after, after_size) = compile(optimized);
    for sample in [
        0u64,
        1,
        2,
        3,
        0x1234_5678_9abc_def0,
        0xabcd_ef01_2345_6789,
        1 << 32,
        0x0000_00ff_0000_0001,
        u64::MAX,
    ] {
        let mut left = vec![0u8; before_size.max(after_size).max(88)];
        left[..8].copy_from_slice(&sample.to_le_bytes());
        let mut right = left.clone();
        assert_eq!(unsafe { before.call(&mut left) }, 0);
        assert_eq!(unsafe { after.call(&mut right) }, 0);
        assert_eq!(&left[16..80], &right[16..80], "sample={sample:#x}");
    }
}

#[test]
fn pair_bitnot_with_and_sinks_single_use_not_past_intervening_load() {
    let mut vregs = VRegAllocator::new();
    let v: Vec<_> = (0..8).map(|_| vregs.alloc()).collect();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient(); 8]);
    func.target_features = crate::features::X86Features::for_test(false).with_bmi1(true);
    let mut block = MBlock::new(BlockId(0));
    block.insts = vec![
        MInst::Load {
            dst: v[0],
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        },
        // Single-use BitNot separated from its And32 consumer by an intervening Load.
        MInst::BitNot {
            dst: v[1],
            src: v[0],
        },
        MInst::Load {
            dst: v[2],
            base: BaseReg::SimState,
            offset: 1,
            size: OpSize::S8,
        },
        MInst::And32 {
            dst: v[3],
            lhs: v[2],
            rhs: v[1],
        },
        // Multi-use BitNot must stay in place.
        MInst::BitNot {
            dst: v[4],
            src: v[2],
        },
        MInst::Load {
            dst: v[5],
            base: BaseReg::SimState,
            offset: 2,
            size: OpSize::S8,
        },
        MInst::And32 {
            dst: v[6],
            lhs: v[5],
            rhs: v[4],
        },
        MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: v[3],
            size: OpSize::S8,
        },
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: v[4],
            size: OpSize::S8,
        },
        MInst::Store {
            base: BaseReg::SimState,
            offset: 24,
            src: v[6],
            size: OpSize::S8,
        },
        MInst::Return,
    ];
    func.push_block(block);

    let mut optimized = func.clone();
    pair_bitnot_with_and(&mut optimized);
    optimized.verify();

    // v[1] = BitNot(v[0]) must now sit immediately before v[3] = And32(v[2], v[1]).
    let insts = &optimized.blocks[0].insts;
    assert_eq!(
        insts[1],
        MInst::Load {
            dst: v[2],
            base: BaseReg::SimState,
            offset: 1,
            size: OpSize::S8,
        }
    );
    assert_eq!(
        insts[2],
        MInst::BitNot {
            dst: v[1],
            src: v[0],
        }
    );
    assert_eq!(
        insts[3],
        MInst::And32 {
            dst: v[3],
            lhs: v[2],
            rhs: v[1],
        }
    );
    // Multi-use v[4] = BitNot(v[2]) remains before v[5] = Load.
    assert_eq!(
        insts[4],
        MInst::BitNot {
            dst: v[4],
            src: v[2],
        }
    );
    assert_eq!(
        insts[5],
        MInst::Load {
            dst: v[5],
            base: BaseReg::SimState,
            offset: 2,
            size: OpSize::S8,
        }
    );

    let (before, before_size) = compile(func);
    let (after, after_size) = compile(optimized);
    for (a, b, c) in [(0u8, 0u8, 0u8), (0, 1, 1), (1, 1, 1), (0xa5, 0x3c, 0xff)] {
        let mut left = vec![0u8; before_size.max(after_size).max(32)];
        left[0] = a;
        left[1] = b;
        left[2] = c;
        let mut right = left.clone();
        assert_eq!(unsafe { before.call(&mut left) }, 0);
        assert_eq!(unsafe { after.call(&mut right) }, 0);
        assert_eq!(&left[8..32], &right[8..32]);
    }
}

#[test]
fn zero_conjunctions_discard_all_helpers_on_exhaustion() {
    let mut original = conjunction(false);
    // Force a rematerialized constant, in addition to a masked value,
    // two ORs, and a comparison with a remaining non-comparison operand.
    let mask = 0x8000_0000_0000_0001;
    let code = &mut original.blocks[0].insts;
    let MInst::CmpImm { lhs, .. } = &mut code[4] else {
        unreachable!();
    };
    *lhs = VReg(11);
    code.splice(
        4..4,
        [
            MInst::LoadImm {
                dst: VReg(10),
                value: mask,
            },
            MInst::And {
                dst: VReg(11),
                lhs: VReg(0),
                rhs: VReg(10),
            },
        ],
    );
    original.spill_descs[10] = SpillDesc::remat(mask);
    original.verify_result().unwrap();

    let mut folded = original.clone();
    fold_zero_conjunctions(&mut folded);
    folded.verify_result().unwrap();
    assert_eq!(folded.vregs.count(), original.vregs.count() + 5);
    assert!(matches!(folded.spill_descs[13].kind, SpillKind::Remat { value } if value == mask));

    check_exhaustion(&original, 5, plan_zero_conjunctions);
}

fn check_exhaustion(
    original: &MFunction,
    needed: u32,
    plan: fn(&MFunction, &mut Rewrites, &mut Helpers) -> Result<(), VRegAllocError>,
) {
    for free in 0..needed {
        let mut f = original.clone();
        Rewrites::stage(&mut f, |func, edits, helpers| {
            // Limit only the provisional allocator. Analysis tables still
            // use the actual inputs, so this needs no billion-entry vectors.
            helpers.vregs.set_next_for_test(u32::MAX - free);
            let result = plan(func, edits, helpers);
            assert_eq!(helpers.descs.len(), free as usize);
            assert_eq!(result, Err(VRegAllocError));
            result
        });
        f.verify_result().unwrap();
        assert_eq!(f.vregs.count(), original.vregs.count());
        assert_eq!(f.spill_descs.len(), original.spill_descs.len());
        assert_eq!(f.to_string(), original.to_string());
    }
}

#[test]
fn tree_exhaustion_keeps_prior_scheduled_roots() {
    let op = TreeOp {
        and: true,
        word32: true,
    };
    let inputs = (0..6).map(|i| (VReg(i), i as usize)).collect::<Vec<_>>();
    for split in [0, 3, 6] {
        let (positive, negative) = inputs.split_at(split);
        let needed = 6 - u32::from(split != 0);
        let build = |alloc: &mut VRegAllocator, descs: &mut Vec<SpillDesc>, queue: &mut Vec<_>| {
            schedule_bitwise_tree(op, VReg(6), positive, negative, alloc, descs, queue)
        };
        let mut alloc = VRegAllocator::new();
        alloc.set_next_for_test(7);
        let mut descs = vec![SpillDesc::transient(); 7];
        let mut queue = vec![];
        assert!(build(&mut alloc, &mut descs, &mut queue).is_some());
        assert_eq!(alloc.count(), 7 + needed);
        assert_eq!(descs.len(), alloc.count() as usize);
        assert_eq!(queue.len(), needed as usize);
        let original = format!("{queue:?}");

        for free in 0..needed {
            alloc.set_next_for_test(u32::MAX - free);
            assert!(build(&mut alloc, &mut descs, &mut queue).is_none());
            assert_eq!(alloc.count(), u32::MAX - free);
            assert_eq!(descs.len(), (7 + needed) as usize);
            assert_eq!(format!("{queue:?}"), original);
        }
    }
}
