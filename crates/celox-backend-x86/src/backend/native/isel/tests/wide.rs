use super::*;

#[test]
fn scalar_unknown_masks_test_whole_words_after_combining_operands() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let high = 1u64 << 63;
    for (op, width) in [
        (BinaryOp::Add, 64),
        (BinaryOp::DivU, 64),
        (BinaryOp::LtU, 1),
        (BinaryOp::Eq, 1),
    ] {
        let mut layout = empty_layout();
        layout.four_state = true;
        for (id, offset, bits) in [(0, 0, 64), (1, 16, 64), (2, 32, width)] {
            layout.offsets.insert(address(id), offset);
            layout.widths.insert(address(id), bits);
            layout.is_4states.insert(address(id), true);
        }
        layout.total_size = 48;
        layout.merged_total_size = 48;
        let mut b = celox_sir::SIRBuilder::new();
        let lhs = b.alloc_logic(64);
        let rhs = b.alloc_logic(64);
        let dst = b.alloc_logic(width);
        b.emit(SIRInstruction::Load(
            lhs,
            region(0),
            SIROffset::Static(0),
            64,
        ));
        b.emit(SIRInstruction::Load(
            rhs,
            region(1),
            SIROffset::Static(0),
            64,
        ));
        b.emit(SIRInstruction::Binary(dst, lhs, op, rhs));
        b.emit(SIRInstruction::Store(
            region(2),
            SIROffset::Static(0),
            width,
            dst,
            vec![],
            vec![],
        ));
        let entry_block_id = b.seal_block(SIRTerminator::Return);
        let (blocks, register_map, _) = b.drain();
        let unit = ExecutionUnit {
            entry_block_id,
            blocks,
            register_map,
        };
        unit.verify();
        let mut f = lower_execution_unit(&unit, &layout, true);
        if op == BinaryOp::Add {
            assert!(!f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(
                i,
                MInst::Cmp {
                    kind: CmpKind::Ne,
                    ..
                }
            )));
        }
        mir_legalize::legalize(&mut f);
        mir_opt::optimize(&mut f);
        let allocation = regalloc::run_regalloc(&mut f).unwrap();
        let emitted = emit::emit(&f, &allocation.assignment, allocation.spill_frame_size).unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        for (left, lm, right, rm) in [
            (1u64, 0, 1u64, 0),
            (1, high, 1, 0),
            (1, 0, 1 | high, high),
            (1, high, 1, high),
            (high, 1, 0, 1),
            (1, 0, 0, 0),
        ] {
            let mut state = [0u8; 48];
            for (i, word) in [left, lm, right, rm].into_iter().enumerate() {
                state[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
            }
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let mask = if width == 1 {
                u64::from(state[33])
            } else {
                u64::from_le_bytes(state[40..48].try_into().unwrap())
            };
            let unknown = lm | rm;
            let expected = if op == BinaryOp::Eq && (left ^ right) & !unknown != 0 {
                0
            } else if unknown != 0 || (op == BinaryOp::DivU && right == 0) {
                mask_for_width(width)
            } else {
                0
            };
            assert_eq!(mask, expected, "{op:?} {left:x}/{lm:x} {right:x}/{rm:x}");
        }
    }
}

#[test]
fn scalar_masks_follow_known_values_but_keep_new_unknowns() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let mut layout = empty_layout();
    layout.four_state = true;
    layout.offsets = [(address(0), 0), (address(1), 8)].into_iter().collect();
    layout.widths = [(address(0), 8), (address(1), 8)].into_iter().collect();
    layout.is_4states = [(address(0), false), (address(1), true)]
        .into_iter()
        .collect();
    layout.total_size = 16;
    layout.merged_total_size = 16;

    let compile = |wide_condition: bool, op: BinaryOp| {
        let mut b = celox_sir::SIRBuilder::new();
        let x = b.alloc_bit(8, false);
        let inverted = b.alloc_logic(8);
        let condition = b.alloc_logic(if wide_condition { 65 } else { 1 });
        let rhs = b.alloc_logic(8);
        let result = b.alloc_logic(8);
        b.emit(SIRInstruction::Load(x, region(0), SIROffset::Static(0), 8));
        b.emit(SIRInstruction::Unary(inverted, UnaryOp::BitNot, x));
        if wide_condition {
            // The low word is known zero. The high bit is X.
            let high = BigUint::from(1u8) << 64usize;
            b.emit(SIRInstruction::Imm(
                condition,
                SIRValue::new_four_state(high.clone(), high),
            ));
        } else {
            b.emit(SIRInstruction::Slice(condition, x, 0, 1));
        }
        b.emit(SIRInstruction::Binary(rhs, x, op, x));
        b.emit(SIRInstruction::Mux(result, condition, inverted, rhs));
        b.emit(SIRInstruction::Store(
            region(1),
            SIROffset::Static(0),
            8,
            result,
            vec![],
            vec![],
        ));
        let entry_block_id = b.seal_block(SIRTerminator::Return);
        let (blocks, register_map, _) = b.drain();
        let unit = ExecutionUnit {
            entry_block_id,
            blocks,
            register_map,
        };
        unit.verify();
        let mut f = lower_execution_unit(&unit, &layout, true);
        if !wide_condition && op == BinaryOp::Or {
            // Only the value selection remains, even before MIR optimization.
            let selects = f
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter(|i| matches!(i, MInst::Select { .. }))
                .count();
            assert_eq!(selects, 1);
        }
        mir_legalize::legalize(&mut f);
        mir_opt::optimize(&mut f);
        let allocation = regalloc::run_regalloc(&mut f).unwrap();
        let emitted = emit::emit(&f, &allocation.assignment, allocation.spill_frame_size).unwrap();
        JitCode::new(&emitted.code).unwrap()
    };
    let run = |jit: &JitCode, x: u8| {
        let mut state = [0u8; 16];
        state[0] = x;
        state[9] = 0xff;
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        (state[8], state[9])
    };
    let known = compile(false, BinaryOp::Or);
    let wide = compile(true, BinaryOp::Or);
    for x in 0..=255u8 {
        assert_eq!(run(&known, x), (if x & 1 == 1 { !x } else { x }, 0));
        assert_eq!(run(&wide, x), (255, 255));
    }
    for op in [
        BinaryOp::DivU,
        BinaryOp::DivS,
        BinaryOp::RemU,
        BinaryOp::RemS,
    ] {
        let jit = compile(false, op);
        assert_eq!(run(&jit, 0), (255, 255), "{op:?}");
        assert_eq!(run(&jit, 1), (254, 0), "{op:?}");
    }
}

#[test]
fn four_state_constant_binary_preserves_unknown_mask() {
    let output_var = VarId::default();
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: output_var,
    };
    let output = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let lhs = RegisterId(0);
    let rhs = RegisterId(1);
    let result = RegisterId(2);
    let logic4 = RegisterType::Logic { width: 4 };
    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Imm(lhs, SIRValue::new_four_state(0b1010u8, 0u8)),
                    SIRInstruction::Imm(rhs, SIRValue::new_four_state(0b0010u8, 0b0011u8)),
                    SIRInstruction::Binary(result, lhs, BinaryOp::Xor, rhs),
                    SIRInstruction::Store(output, SIROffset::Static(0), 4, result, vec![], vec![]),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: [
            (lhs, logic4.clone()),
            (rhs, logic4.clone()),
            (result, logic4),
        ]
        .into_iter()
        .collect(),
    };
    unit.verify();

    let mut layout = empty_layout();
    layout.four_state = true;
    layout.offsets.insert(output_abs, 0);
    layout.widths.insert(output_abs, 4);
    layout.is_4states.insert(output_abs, true);
    layout.total_size = 2;
    layout.working_base_offset = 2;
    layout.sparse_base_offset = 2;
    layout.merged_total_size = 2;
    layout.triggered_bits_offset = 2;
    layout.scratch_base_offset = 2;

    let mut function = lower_execution_unit(&unit, &layout, true);
    function.verify();
    mir_legalize::legalize(&mut function);
    mir_opt::optimize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
    function.verify();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = vec![0u8; 2];
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(state[0] & 0b1111, 0b1011, "value plane");
    assert_eq!(state[1] & 0b1111, 0b0011, "mask plane");
}

#[test]
fn repeated_msb_concat_uses_constant_work_in_both_planes() {
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId::default(),
    };
    let output = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let sign = RegisterId(0);
    let low = RegisterId(1);
    let result = RegisterId(2);
    let low_value = 0x89ab_cdefu64;
    let low_mask = 0x00ff_00ffu64;

    for four_state in [false, true] {
        let unit = ExecutionUnit {
            entry_block_id: SirBlockId(0),
            blocks: [(
                SirBlockId(0),
                BasicBlock {
                    id: SirBlockId(0),
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Imm(
                            sign,
                            SIRValue::new_four_state(1u8, u8::from(four_state)),
                        ),
                        SIRInstruction::Imm(
                            low,
                            SIRValue::new_four_state(
                                low_value,
                                if four_state { low_mask } else { 0 },
                            ),
                        ),
                        SIRInstruction::Concat(
                            result,
                            std::iter::repeat_n(sign, 32)
                                .chain(std::iter::once(low))
                                .collect(),
                        ),
                        SIRInstruction::Store(
                            output,
                            SIROffset::Static(0),
                            64,
                            result,
                            vec![],
                            vec![],
                        ),
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [
                (sign, RegisterType::Logic { width: 1 }),
                (low, RegisterType::Logic { width: 32 }),
                (result, RegisterType::Logic { width: 64 }),
            ]
            .into_iter()
            .collect(),
        };
        unit.verify();

        let mut layout = empty_layout();
        layout.four_state = four_state;
        layout.offsets.insert(output_abs, 0);
        layout.widths.insert(output_abs, 64);
        layout.is_4states.insert(output_abs, four_state);
        layout.total_size = if four_state { 16 } else { 8 };
        layout.working_base_offset = layout.total_size;
        layout.sparse_base_offset = layout.total_size;
        layout.merged_total_size = layout.total_size;
        layout.triggered_bits_offset = layout.total_size;
        layout.scratch_base_offset = layout.total_size;

        let mut function = lower_execution_unit(&unit, &layout, four_state);
        function.verify();
        let instructions = function
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .collect::<Vec<_>>();
        let expected_planes = if four_state { 2 } else { 1 };
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::Neg { .. }))
                .count(),
            expected_planes
        );
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::ShlImm { imm: 32, .. }))
                .count(),
            expected_planes
        );
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::Or { .. }))
                .count(),
            expected_planes
        );

        mir_legalize::legalize(&mut function);
        mir_opt::optimize(&mut function);
        let allocation = regalloc::run_regalloc(&mut function).unwrap();
        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
        function.verify();
        let emitted = emit::emit(
            &function,
            &allocation.assignment,
            allocation.spill_frame_size,
        )
        .unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let mut state = vec![0u8; layout.total_size];
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(
            u64::from_le_bytes(state[..8].try_into().unwrap()),
            0xffff_ffff_0000_0000 | low_value
        );
        if four_state {
            assert_eq!(
                u64::from_le_bytes(state[8..16].try_into().unwrap()),
                0xffff_ffff_0000_0000 | low_mask
            );
        }
    }
}

#[test]
fn narrow_repeated_msb_concat_uses_constant_work_in_both_planes() {
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId::default(),
    };
    let output = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let repeated = RegisterId(0);
    let low = RegisterId(1);
    let result = RegisterId(2);

    for four_state in [false, true] {
        let unit = ExecutionUnit {
            entry_block_id: SirBlockId(0),
            blocks: [(
                SirBlockId(0),
                BasicBlock {
                    id: SirBlockId(0),
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Imm(
                            repeated,
                            SIRValue::new_four_state(1u8, u8::from(four_state)),
                        ),
                        SIRInstruction::Imm(
                            low,
                            SIRValue::new_four_state(0x5au8, if four_state { 0x0fu8 } else { 0u8 }),
                        ),
                        SIRInstruction::Concat(
                            result,
                            std::iter::repeat_n(repeated, 8)
                                .chain(std::iter::once(low))
                                .collect(),
                        ),
                        SIRInstruction::Store(
                            output,
                            SIROffset::Static(0),
                            16,
                            result,
                            vec![],
                            vec![],
                        ),
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [
                (repeated, RegisterType::Logic { width: 1 }),
                (low, RegisterType::Logic { width: 8 }),
                (result, RegisterType::Logic { width: 16 }),
            ]
            .into_iter()
            .collect(),
        };
        unit.verify();

        let mut layout = empty_layout();
        layout.four_state = four_state;
        layout.offsets.insert(output_abs, 0);
        layout.widths.insert(output_abs, 16);
        layout.is_4states.insert(output_abs, four_state);
        layout.total_size = if four_state { 4 } else { 2 };
        layout.working_base_offset = layout.total_size;
        layout.sparse_base_offset = layout.total_size;
        layout.merged_total_size = layout.total_size;
        layout.triggered_bits_offset = layout.total_size;
        layout.scratch_base_offset = layout.total_size;

        let mut function = lower_execution_unit(&unit, &layout, four_state);
        function.verify();
        let instructions = function
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .collect::<Vec<_>>();
        let expected_planes = if four_state { 2 } else { 1 };
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::Neg { .. }))
                .count(),
            expected_planes
        );
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::AndImm32 { imm: 0xff00, .. }))
                .count(),
            expected_planes
        );
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::Or { .. }))
                .count(),
            expected_planes
        );

        mir_legalize::legalize(&mut function);
        mir_opt::optimize(&mut function);
        let allocation = regalloc::run_regalloc(&mut function).unwrap();
        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
        function.verify();
        let emitted = emit::emit(
            &function,
            &allocation.assignment,
            allocation.spill_frame_size,
        )
        .unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let mut state = vec![0u8; layout.total_size];
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(u16::from_le_bytes(state[..2].try_into().unwrap()), 0xff5a);
        if four_state {
            assert_eq!(u16::from_le_bytes(state[2..4].try_into().unwrap()), 0xff0f);
        }
    }
}

#[test]
fn three_copies_of_one_bit_make_one_fill_per_plane() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let mut b = celox_sir::SIRBuilder::new();
    let bit = b.alloc_logic(1);
    let dst = b.alloc_logic(3);
    b.emit(SIRInstruction::Load(
        bit,
        region(0),
        SIROffset::Static(0),
        1,
    ));
    b.emit(SIRInstruction::Concat(dst, vec![bit; 3]));
    b.emit(SIRInstruction::Store(
        region(1),
        SIROffset::Static(0),
        3,
        dst,
        vec![],
        vec![],
    ));
    let entry_block_id = b.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = b.drain();
    let unit = ExecutionUnit {
        entry_block_id,
        blocks,
        register_map,
    };
    unit.verify();
    for four_state in [false, true] {
        let mut layout = empty_layout();
        layout.four_state = four_state;
        for (id, offset, width) in [(0, 0, 1), (1, 2, 3)] {
            layout.offsets.insert(address(id), offset);
            layout.widths.insert(address(id), width);
            layout.is_4states.insert(address(id), four_state);
        }
        layout.total_size = 4;
        layout.merged_total_size = 4;
        let mut f = lower_execution_unit(&unit, &layout, four_state);
        f.verify();
        let fills = f
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .filter(|i| matches!(i, MInst::Neg { .. }))
            .count();
        assert_eq!(fills, if four_state { 2 } else { 1 });
        mir_legalize::legalize(&mut f);
        mir_opt::optimize(&mut f);
        let allocation = regalloc::run_regalloc(&mut f).unwrap();
        mir_opt::post_regalloc_peephole(&mut f, &allocation.assignment);
        let emitted = emit::emit(&f, &allocation.assignment, allocation.spill_frame_size).unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        for value in [0, 1] {
            for mask in 0..=u8::from(four_state) {
                let mut state = [value, mask, 0, 0];
                assert_eq!(unsafe { jit.call(&mut state) }, 0);
                assert_eq!(state, [value, mask, value * 7, mask * 7]);
            }
        }
    }
}

#[test]
fn static_padded_element_loads_mask_padding_before_concat() {
    let array_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(0),
    };
    let output_abs = AbsoluteAddr {
        var_id: VarId(1),
        ..array_abs
    };
    let array = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, array_abs);
    let output = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let low = RegisterId(0);
    let high = RegisterId(1);
    let result = RegisterId(2);
    for width in [24usize, 1, 3, 7, 9, 15, 17, 31, 33, 40, 48, 51, 57, 63] {
        for four_state in [false, true] {
            let stride = width.div_ceil(8).next_power_of_two();
            let plane_size = stride * 2;
            let result_width = width * 2;
            let unit = ExecutionUnit {
                entry_block_id: SirBlockId(0),
                blocks: [(
                    SirBlockId(0),
                    BasicBlock {
                        id: SirBlockId(0),
                        params: vec![],
                        instructions: vec![
                            SIRInstruction::Load(low, array, SIROffset::Static(0), width),
                            SIRInstruction::Load(high, array, SIROffset::Static(width), width),
                            SIRInstruction::Concat(result, vec![high, low]),
                            SIRInstruction::Store(
                                output,
                                SIROffset::Static(0),
                                result_width,
                                result,
                                vec![],
                                vec![],
                            ),
                        ],
                        terminator: SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map: [(low, width), (high, width), (result, result_width)]
                    .into_iter()
                    .map(|(register, width)| {
                        (
                            register,
                            if four_state {
                                RegisterType::Logic { width }
                            } else {
                                RegisterType::Bit {
                                    width,
                                    signed: false,
                                }
                            },
                        )
                    })
                    .collect(),
            };
            let mut layout = empty_layout();
            layout.four_state = four_state;
            layout.mode = MemoryLayoutMode::ElementStrided;
            layout.offsets = [(array_abs, 0), (output_abs, 32)].into_iter().collect();
            layout.widths = [(array_abs, result_width), (output_abs, result_width)]
                .into_iter()
                .collect();
            layout.is_4states = [(array_abs, four_state), (output_abs, four_state)]
                .into_iter()
                .collect();
            layout.unpacked_arrays.insert(
                array_abs,
                celox_state_layout::UnpackedArrayLayout {
                    element_width: width,
                    element_count: 2,
                    element_stride: stride,
                    plane_size,
                },
            );
            layout.total_size = 80;
            layout.working_base_offset = 80;
            layout.sparse_base_offset = 80;
            layout.merged_total_size = 80;
            layout.triggered_bits_offset = 80;
            layout.scratch_base_offset = 80;

            let mut function = lower_execution_unit(&unit, &layout, four_state);
            mir_legalize::legalize(&mut function);
            mir_opt::optimize(&mut function);
            let allocation = regalloc::run_regalloc(&mut function).unwrap();
            mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
            function.verify();
            let emitted = emit::emit(
                &function,
                &allocation.assignment,
                allocation.spill_frame_size,
            )
            .unwrap();
            let jit = JitCode::new(&emitted.code).unwrap();

            let mut state = vec![0xa5u8; 80];
            let element_mask = mask_for_width(width);
            let result_mask = (BigUint::from(1u8) << result_width) - 1u8;
            let planes = [
                [0x1234_5678_0012_3456u64, 0x5543_2100_0065_4321],
                [0x0001_0204_0008_1020, 0x0102_0400_0810_2000],
            ];
            for (plane, values) in planes
                .iter()
                .enumerate()
                .take(if four_state { 2 } else { 1 })
            {
                for (element, value) in values.iter().enumerate() {
                    let padded = value | !element_mask;
                    let start = plane * plane_size + element * stride;
                    state[start..start + stride].copy_from_slice(&padded.to_le_bytes()[..stride]);
                }
            }
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            for (plane, values) in planes
                .iter()
                .enumerate()
                .take(if four_state { 2 } else { 1 })
            {
                let start = 32 + plane * result_width.div_ceil(8);
                let actual =
                    BigUint::from_bytes_le(&state[start..start + result_width.div_ceil(8)])
                        & &result_mask;
                let expected = (BigUint::from(values[1] & element_mask) << width)
                    | BigUint::from(values[0] & element_mask);
                assert_eq!(
                    actual, expected,
                    "width={width}, four_state={four_state}, plane={plane}"
                );
            }
            assert_eq!(&state[64..], &[0xa5; 16]);
        }
    }
}

#[test]
fn wide_block_parameter_preallocation_ignores_block_map_order() {
    let source = RegisterId(0);
    let first_param = RegisterId(1);
    let second_param = RegisterId(2);
    let entry = BasicBlock {
        id: SirBlockId(0),
        params: vec![],
        instructions: vec![SIRInstruction::Imm(
            source,
            SIRValue::new(BigUint::from(0x1234u64)),
        )],
        terminator: SIRTerminator::Jump(SirBlockId(2), vec![source]),
    };
    let first = BasicBlock {
        id: SirBlockId(1),
        params: vec![first_param],
        instructions: vec![],
        terminator: SIRTerminator::Return,
    };
    let second = BasicBlock {
        id: SirBlockId(2),
        params: vec![second_param],
        instructions: vec![],
        terminator: SIRTerminator::Jump(SirBlockId(1), vec![second_param]),
    };
    let register_map = [source, first_param, second_param]
        .into_iter()
        .map(|register| {
            (
                register,
                RegisterType::Bit {
                    width: 128,
                    signed: false,
                },
            )
        })
        .collect::<HashMap<_, _>>();
    let make_eu = |blocks: Vec<(SirBlockId, BasicBlock<RegionedAbsoluteAddr>)>| ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: blocks.into_iter().collect(),
        register_map: register_map.clone(),
    };
    let forward = make_eu(vec![
        (SirBlockId(0), entry.clone()),
        (SirBlockId(1), first.clone()),
        (SirBlockId(2), second.clone()),
    ]);
    let reverse = make_eu(vec![
        (SirBlockId(2), second),
        (SirBlockId(1), first),
        (SirBlockId(0), entry),
    ]);

    let forward = lower_execution_unit(&forward, &empty_layout(), false);
    let reverse = lower_execution_unit(&reverse, &empty_layout(), false);

    assert_eq!(forward.to_string(), reverse.to_string());
}

#[test]
fn narrow_wide_shift_uses_only_chunks_covered_by_the_result() {
    let input_var = VarId::default();
    let output_var = VarId::from_raw(1);
    let crossing_output_var = VarId::from_raw(2);
    let input_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: input_var,
    };
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: output_var,
    };
    let crossing_output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: crossing_output_var,
    };
    let input_addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, input_abs);
    let output_addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let crossing_output_addr =
        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, crossing_output_abs);

    let wide = RegisterId(0);
    let bit_index = RegisterId(1);
    let gate = RegisterId(2);
    let sign_index = RegisterId(3);
    let shifted = RegisterId(4);
    let extended = RegisterId(5);
    let crossing_index = RegisterId(6);
    let crossing = RegisterId(7);
    let eu = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Load(wide, input_addr, SIROffset::Static(0), 128),
                    SIRInstruction::Imm(bit_index, SIRValue::new(15u8)),
                    SIRInstruction::Binary(gate, wide, BinaryOp::Shr, bit_index),
                    SIRInstruction::Imm(sign_index, SIRValue::new(31u8)),
                    SIRInstruction::Binary(shifted, gate, BinaryOp::Shl, sign_index),
                    SIRInstruction::Binary(extended, shifted, BinaryOp::Sar, sign_index),
                    SIRInstruction::Imm(crossing_index, SIRValue::new(60u8)),
                    SIRInstruction::Binary(crossing, wide, BinaryOp::Shr, crossing_index),
                    SIRInstruction::Store(
                        output_addr,
                        SIROffset::Static(0),
                        32,
                        extended,
                        vec![],
                        vec![],
                    ),
                    SIRInstruction::Store(
                        crossing_output_addr,
                        SIROffset::Static(0),
                        8,
                        crossing,
                        vec![],
                        vec![],
                    ),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: [
            (
                wide,
                RegisterType::Bit {
                    width: 128,
                    signed: false,
                },
            ),
            (
                bit_index,
                RegisterType::Bit {
                    width: 8,
                    signed: false,
                },
            ),
            (
                gate,
                RegisterType::Bit {
                    width: 1,
                    signed: false,
                },
            ),
            (
                sign_index,
                RegisterType::Bit {
                    width: 6,
                    signed: false,
                },
            ),
            (
                shifted,
                RegisterType::Bit {
                    width: 32,
                    signed: true,
                },
            ),
            (
                extended,
                RegisterType::Bit {
                    width: 32,
                    signed: true,
                },
            ),
            (
                crossing_index,
                RegisterType::Bit {
                    width: 8,
                    signed: false,
                },
            ),
            (
                crossing,
                RegisterType::Bit {
                    width: 8,
                    signed: false,
                },
            ),
        ]
        .into_iter()
        .collect(),
    };
    eu.verify();

    let layout = MemoryLayout {
        trace: None,
        settle: None,
        four_state: false,
        mode: MemoryLayoutMode::Packed,
        unpacked_arrays: HashMap::default(),
        offsets: [(input_abs, 0), (output_abs, 16), (crossing_output_abs, 20)]
            .into_iter()
            .collect(),
        widths: [(input_abs, 128), (output_abs, 32), (crossing_output_abs, 8)]
            .into_iter()
            .collect(),
        is_4states: [
            (input_abs, false),
            (output_abs, false),
            (crossing_output_abs, false),
        ]
        .into_iter()
        .collect(),
        total_size: 24,
        working_offsets: HashMap::default(),
        working_base_offset: 24,
        sparse_offsets: HashMap::default(),
        sparse_base_offset: 24,
        sparse_layouts: HashMap::default(),
        sparse_active_bits_offset: 24,
        sparse_active_capacity: 0,
        merged_total_size: 24,
        triggered_bits_offset: 24,
        triggered_bits_total_size: 0,
        scratch_base_offset: 24,
        scratch_size: 0,
        runtime_event_capacity: 0,
        runtime_event_slot_size: 0,
        runtime_event_buffer_size: 0,
        runtime_event_site_layouts: vec![],
        call_stack: None,
    };

    let mut function = lower_execution_unit(&eu, &layout, false);
    function.verify();
    assert!(
        !function
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .any(|instruction| matches!(instruction, MInst::ShlImm { imm: 49, .. })),
        "a one-bit extraction wholly inside the low word must not combine the next word"
    );
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .any(|instruction| matches!(instruction, MInst::ShlImm { imm: 4, .. })),
        "an eight-bit extraction starting at bit 60 must combine the next word"
    );
    mir_legalize::legalize(&mut function);
    function.verify();
    mir_opt::optimize(&mut function);
    function.verify();
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
    function.verify();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = vec![0u8; 24];
    state[1] = 0x80;
    state[7] = 0x80;
    state[8] = 0x01;
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(&state[16..20], &u32::MAX.to_le_bytes());
    assert_eq!(state[20], 0x18);
}

#[test]
fn wide_shift_result_is_canonical_before_mux_condition() {
    let input_var = VarId::default();
    let output_var = VarId::from_raw(1);
    let input_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: input_var,
    };
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: output_var,
    };
    let input_addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, input_abs);
    let output_addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);

    let wide = RegisterId(0);
    let bit_index = RegisterId(1);
    let gate = RegisterId(2);
    let then_value = RegisterId(3);
    let else_value = RegisterId(4);
    let selected = RegisterId(5);
    let eu = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Load(wide, input_addr, SIROffset::Static(0), 128),
                    SIRInstruction::Imm(bit_index, SIRValue::new(65u8)),
                    SIRInstruction::Binary(gate, wide, BinaryOp::Shr, bit_index),
                    SIRInstruction::Imm(then_value, SIRValue::new(u32::MAX)),
                    SIRInstruction::Imm(else_value, SIRValue::new(0u8)),
                    SIRInstruction::Mux(selected, gate, then_value, else_value),
                    SIRInstruction::Store(
                        output_addr,
                        SIROffset::Static(0),
                        32,
                        selected,
                        vec![],
                        vec![],
                    ),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: [
            (
                wide,
                RegisterType::Bit {
                    width: 128,
                    signed: false,
                },
            ),
            (
                bit_index,
                RegisterType::Bit {
                    width: 8,
                    signed: false,
                },
            ),
            (
                gate,
                RegisterType::Bit {
                    width: 1,
                    signed: false,
                },
            ),
            (
                then_value,
                RegisterType::Bit {
                    width: 32,
                    signed: false,
                },
            ),
            (
                else_value,
                RegisterType::Bit {
                    width: 32,
                    signed: false,
                },
            ),
            (
                selected,
                RegisterType::Bit {
                    width: 32,
                    signed: false,
                },
            ),
        ]
        .into_iter()
        .collect(),
    };
    eu.verify();

    let layout = MemoryLayout {
        trace: None,
        settle: None,
        four_state: false,
        mode: MemoryLayoutMode::Packed,
        unpacked_arrays: HashMap::default(),
        offsets: [(input_abs, 0), (output_abs, 16)].into_iter().collect(),
        widths: [(input_abs, 128), (output_abs, 32)].into_iter().collect(),
        is_4states: [(input_abs, false), (output_abs, false)]
            .into_iter()
            .collect(),
        total_size: 24,
        working_offsets: HashMap::default(),
        working_base_offset: 24,
        sparse_offsets: HashMap::default(),
        sparse_base_offset: 24,
        sparse_layouts: HashMap::default(),
        sparse_active_bits_offset: 24,
        sparse_active_capacity: 0,
        merged_total_size: 24,
        triggered_bits_offset: 24,
        triggered_bits_total_size: 0,
        scratch_base_offset: 24,
        scratch_size: 0,
        runtime_event_capacity: 0,
        runtime_event_slot_size: 0,
        runtime_event_buffer_size: 0,
        runtime_event_site_layouts: vec![],
        call_stack: None,
    };

    let mut function = lower_execution_unit(&eu, &layout, false);
    function.verify();
    mir_legalize::legalize(&mut function);
    function.verify();
    mir_opt::optimize(&mut function);
    function.verify();
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
    function.verify();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = vec![0u8; 24];
    state[8] = 0x04; // bit 66 = 1, bit 65 = 0
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(&state[16..20], &0u32.to_le_bytes());
}

#[test]
fn wide_repeated_msb_chunk_uses_constant_work_in_both_planes() {
    let output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId::default(),
    };
    let output = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, output_abs);
    let sign = RegisterId(0);
    let low = RegisterId(1);
    let result = RegisterId(2);
    let low_value = 0x89ab_cdef_0123_4567u64;
    let low_mask = 0x00ff_00ff_000f_000fu64;

    for four_state in [false, true] {
        let unit = ExecutionUnit {
            entry_block_id: SirBlockId(0),
            blocks: [(
                SirBlockId(0),
                BasicBlock {
                    id: SirBlockId(0),
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Imm(
                            sign,
                            SIRValue::new_four_state(1u8, u8::from(four_state)),
                        ),
                        SIRInstruction::Imm(
                            low,
                            SIRValue::new_four_state(
                                low_value,
                                if four_state { low_mask } else { 0 },
                            ),
                        ),
                        SIRInstruction::Concat(
                            result,
                            std::iter::repeat_n(sign, 64)
                                .chain(std::iter::once(low))
                                .collect(),
                        ),
                        SIRInstruction::Store(
                            output,
                            SIROffset::Static(0),
                            128,
                            result,
                            vec![],
                            vec![],
                        ),
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [
                (sign, RegisterType::Logic { width: 1 }),
                (low, RegisterType::Logic { width: 64 }),
                (result, RegisterType::Logic { width: 128 }),
            ]
            .into_iter()
            .collect(),
        };
        unit.verify();

        let mut layout = empty_layout();
        layout.four_state = four_state;
        layout.offsets.insert(output_abs, 0);
        layout.widths.insert(output_abs, 128);
        layout.is_4states.insert(output_abs, four_state);
        layout.total_size = if four_state { 32 } else { 16 };
        layout.working_base_offset = layout.total_size;
        layout.sparse_base_offset = layout.total_size;
        layout.merged_total_size = layout.total_size;
        layout.triggered_bits_offset = layout.total_size;
        layout.scratch_base_offset = layout.total_size;

        let mut function = lower_execution_unit(&unit, &layout, four_state);
        function.verify();
        let instructions = function
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .collect::<Vec<_>>();
        let expected_planes = if four_state { 2 } else { 1 };
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::Neg { .. }))
                .count(),
            expected_planes,
            "{instructions:#?}"
        );
        assert_eq!(
            instructions
                .iter()
                .filter(|instruction| matches!(instruction, MInst::ShlImm { .. }))
                .count(),
            0,
            "{instructions:#?}"
        );

        mir_legalize::legalize(&mut function);
        mir_opt::optimize(&mut function);
        let allocation = regalloc::run_regalloc(&mut function).unwrap();
        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
        function.verify();
        let emitted = emit::emit(
            &function,
            &allocation.assignment,
            allocation.spill_frame_size,
        )
        .unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let mut state = vec![0u8; layout.total_size];
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(
            u64::from_le_bytes(state[..8].try_into().unwrap()),
            low_value
        );
        assert_eq!(
            u64::from_le_bytes(state[8..16].try_into().unwrap()),
            u64::MAX
        );
        if four_state {
            assert_eq!(
                u64::from_le_bytes(state[16..24].try_into().unwrap()),
                low_mask
            );
            assert_eq!(
                u64::from_le_bytes(state[24..32].try_into().unwrap()),
                u64::MAX
            );
        }
    }
}

fn runtime_wide_shift_fixture(
    width: usize,
    arithmetic: bool,
) -> (ExecutionUnit<RegionedAbsoluteAddr>, MemoryLayout) {
    let operations = if arithmetic {
        vec![BinaryOp::Shl, BinaryOp::Shr, BinaryOp::Sar]
    } else {
        vec![BinaryOp::Shl, BinaryOp::Shr]
    };
    let bytes = width.div_ceil(64) * 8;
    let mut layout = empty_layout();
    let mut addresses = Vec::new();
    for index in 0..operations.len() + 2 {
        let address = AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: VarId::from_raw(index as _),
        };
        let offset = match index {
            0 => 0,
            1 => bytes,
            _ => bytes + 8 + (index - 2) * bytes,
        };
        layout.offsets.insert(address, offset);
        layout
            .widths
            .insert(address, if index == 1 { 64 } else { width });
        layout.is_4states.insert(address, false);
        addresses.push(RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            address,
        ));
    }
    let total = bytes * (operations.len() + 1) + 8;
    layout.total_size = total;
    layout.working_base_offset = total;
    layout.sparse_base_offset = total;
    layout.merged_total_size = total;
    layout.triggered_bits_offset = total;
    layout.scratch_base_offset = total;
    let mut instructions = vec![
        SIRInstruction::Load(RegisterId(0), addresses[0], SIROffset::Static(0), width),
        SIRInstruction::Load(RegisterId(1), addresses[1], SIROffset::Static(0), 64),
    ];
    for (index, operation) in operations.iter().enumerate() {
        let result = RegisterId(index + 2);
        instructions.push(SIRInstruction::Binary(
            result,
            RegisterId(0),
            *operation,
            RegisterId(1),
        ));
        instructions.push(SIRInstruction::Store(
            addresses[index + 2],
            SIROffset::Static(0),
            width,
            result,
            vec![],
            vec![],
        ));
    }
    let eu = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions,
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: (0..operations.len() + 2)
            .map(|index| {
                (
                    RegisterId(index),
                    RegisterType::Bit {
                        width: if index == 1 { 64 } else { width },
                        signed: index != 1 && arithmetic,
                    },
                )
            })
            .collect(),
    };
    eu.verify();
    (eu, layout)
}

#[test]
fn runtime_wide_shift_network_preserves_boundaries_and_sign_fill() {
    for width in [65usize, 128, 192, 257, 512] {
        // Non-word-aligned logical shifts also exercise the final partial word.
        let arithmetic = width.is_multiple_of(64);
        let (eu, layout) = runtime_wide_shift_fixture(width, arithmetic);
        let mut function = lower_execution_unit(&eu, &layout, false);
        function.verify();
        mir_legalize::legalize(&mut function);
        mir_opt::optimize(&mut function);
        let allocation = regalloc::run_regalloc(&mut function).unwrap();
        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
        function.verify();
        let emitted = emit::emit(
            &function,
            &allocation.assignment,
            allocation.spill_frame_size,
        )
        .unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let bytes = width.div_ceil(64) * 8;
        let mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
        let patterned = BigUint::from_bytes_le(
            &(0..bytes)
                .map(|i| (i.wrapping_mul(73) + 19) as u8)
                .collect::<Vec<_>>(),
        ) & &mask;
        let patterns = [
            BigUint::from(0u8),
            mask.clone(),
            BigUint::from(1u8) << (width - 1),
            patterned,
        ];
        for input in patterns {
            for shift in [
                0u64,
                1,
                31,
                63,
                64,
                65,
                127,
                width as u64 - 1,
                width as u64,
                width as u64 + 1,
                1023,
                u64::MAX,
            ] {
                let mut state = vec![0u8; layout.total_size];
                let encoded = input.to_bytes_le();
                state[..encoded.len()].copy_from_slice(&encoded);
                state[bytes..bytes + 8].copy_from_slice(&shift.to_le_bytes());
                assert_eq!(unsafe { jit.call(&mut state) }, 0);
                let left = if shift < width as u64 {
                    (&input << shift as usize) & &mask
                } else {
                    BigUint::from(0u8)
                };
                let right = if shift < width as u64 {
                    &input >> shift as usize
                } else {
                    BigUint::from(0u8)
                };
                let signed = if !input.bit(width as u64 - 1) {
                    right.clone()
                } else if shift >= width as u64 {
                    mask.clone()
                } else {
                    &right
                        | (&mask
                            ^ ((BigUint::from(1u8) << (width - shift as usize))
                                - BigUint::from(1u8)))
                };
                for (index, expected) in [left, right, signed]
                    .into_iter()
                    .take(if arithmetic { 3 } else { 2 })
                    .enumerate()
                {
                    let offset = bytes + 8 + index * bytes;
                    let actual = BigUint::from_bytes_le(&state[offset..offset + bytes]) & &mask;
                    assert_eq!(
                        actual, expected,
                        "width={width} shift={shift} operation={index} input={input}"
                    );
                }
            }
        }
    }
}

#[test]
fn runtime_wide_shift_instruction_growth_is_not_quadratic() {
    let mut counts = Vec::new();
    for width in [512usize, 1024, 2048, 4096] {
        let (eu, layout) = runtime_wide_shift_fixture(width, true);
        let function = lower_execution_unit(&eu, &layout, false);
        function.verify();
        counts.push(
            function
                .blocks
                .iter()
                .map(|block| block.insts.len())
                .sum::<usize>(),
        );
    }
    for pair in counts.windows(2) {
        assert!(
            pair[1] < 3 * pair[0],
            "doubling widths must not quadruple generated work: {counts:?}"
        );
    }
}

#[test]
fn four_state_sar_uses_sign_fill_past_the_logical_source_words() {
    // Construct SIR directly: the language builder normally narrows wide
    // counts. The backend also accepts a wider count or result in this ABI.
    for count_width in [129usize, 257, 32] {
        for result_width in [65usize, 129] {
            for constant in [false, true] {
                for value_sign in [false, true] {
                    for mask_sign in [false, true] {
                        let input_abs = AbsoluteAddr {
                            instance_id: InstanceId(0),
                            var_id: VarId::default(),
                        };
                        let output_abs = AbsoluteAddr {
                            var_id: VarId::from_raw(1),
                            ..input_abs
                        };
                        let address =
                            |abs| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, abs);
                        let lhs = RegisterId(0);
                        let rhs = RegisterId(1);
                        let result = RegisterId(2);
                        let sign = BigUint::from(1u8) << 64usize;
                        let payload = BigUint::from(5u8)
                            | if value_sign {
                                sign.clone()
                            } else {
                                BigUint::default()
                            };
                        let mask = if mask_sign { sign } else { BigUint::default() };
                        let unit = ExecutionUnit {
                            entry_block_id: SirBlockId(0),
                            blocks: [(
                                SirBlockId(0),
                                BasicBlock {
                                    id: SirBlockId(0),
                                    params: vec![],
                                    instructions: vec![
                                        SIRInstruction::Imm(
                                            lhs,
                                            SIRValue::new_four_state(payload, mask),
                                        ),
                                        if constant {
                                            SIRInstruction::Imm(rhs, SIRValue::new(64u8))
                                        } else {
                                            SIRInstruction::Load(
                                                rhs,
                                                address(input_abs),
                                                SIROffset::Static(0),
                                                count_width,
                                            )
                                        },
                                        SIRInstruction::Binary(result, lhs, BinaryOp::Sar, rhs),
                                        SIRInstruction::Store(
                                            address(output_abs),
                                            SIROffset::Static(0),
                                            result_width,
                                            result,
                                            vec![],
                                            vec![],
                                        ),
                                    ],
                                    terminator: SIRTerminator::Return,
                                },
                            )]
                            .into_iter()
                            .collect(),
                            register_map: [(lhs, 65), (rhs, count_width), (result, result_width)]
                                .into_iter()
                                .map(|(reg, width)| (reg, RegisterType::Logic { width }))
                                .collect(),
                        };
                        unit.verify();
                        let mut layout = empty_layout();
                        layout.four_state = true;
                        for (abs, offset, width) in
                            [(input_abs, 0, count_width), (output_abs, 128, result_width)]
                        {
                            layout.offsets.insert(abs, offset);
                            layout.widths.insert(abs, width);
                            layout.is_4states.insert(abs, true);
                        }
                        layout.total_size = 256;
                        layout.working_base_offset = 256;
                        layout.sparse_base_offset = 256;
                        layout.merged_total_size = 256;
                        layout.triggered_bits_offset = 256;
                        layout.scratch_base_offset = 256;
                        let mut function = lower_execution_unit(&unit, &layout, true);
                        function.verify();
                        mir_legalize::legalize(&mut function);
                        mir_opt::optimize(&mut function);
                        let allocation = regalloc::run_regalloc(&mut function).unwrap();
                        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
                        function.verify();
                        let emitted = emit::emit(
                            &function,
                            &allocation.assignment,
                            allocation.spill_frame_size,
                        )
                        .unwrap();
                        let jit = JitCode::new(&emitted.code).unwrap();
                        let mut state = vec![0u8; 256];
                        state[0] = 64;
                        assert_eq!(unsafe { jit.call(&mut state) }, 0);
                        let bytes = result_width.div_ceil(8);
                        let full = (BigUint::from(1u8) << result_width) - 1u8;
                        let actual = (
                            BigUint::from_bytes_le(&state[128..128 + bytes]) & &full,
                            BigUint::from_bytes_le(&state[128 + bytes..128 + 2 * bytes]) & &full,
                        );
                        let expected = (
                            if value_sign {
                                full.clone()
                            } else {
                                BigUint::default()
                            },
                            if mask_sign { full } else { BigUint::default() },
                        );
                        assert_eq!(
                            actual, expected,
                            "count_width={count_width} result_width={result_width} constant={constant} value_sign={value_sign} mask_sign={mask_sign}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn widened_zero_compares_equal_to_a_zero_wide_load() {
    for four_state in [false, true] {
        let a = AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: VarId(0),
        };
        let o = AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: VarId(1),
        };
        let address = |a| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, a);
        let [loaded, zero, widened, equal, result] = std::array::from_fn(RegisterId);
        let unit = ExecutionUnit {
            entry_block_id: SirBlockId(0),
            blocks: [(
                SirBlockId(0),
                BasicBlock {
                    id: SirBlockId(0),
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Load(loaded, address(a), SIROffset::Static(0), 100),
                        SIRInstruction::Imm(zero, SIRValue::new(0u8)),
                        SIRInstruction::Unary(widened, UnaryOp::Ident, zero),
                        SIRInstruction::Binary(equal, loaded, BinaryOp::Eq, widened),
                        SIRInstruction::Unary(result, UnaryOp::ToTwoState, equal),
                        SIRInstruction::Store(
                            address(o),
                            SIROffset::Static(0),
                            1,
                            result,
                            vec![],
                            vec![],
                        ),
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [
                (loaded, RegisterType::Logic { width: 100 }),
                (
                    zero,
                    RegisterType::Bit {
                        width: 32,
                        signed: false,
                    },
                ),
                (
                    widened,
                    RegisterType::Bit {
                        width: 100,
                        signed: false,
                    },
                ),
                (equal, RegisterType::Logic { width: 1 }),
                (
                    result,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        unit.verify();
        let mut layout = empty_layout();
        let output_offset = if four_state { 32 } else { 16 };
        let state_size = output_offset + 1;
        layout.four_state = four_state;
        layout.offsets = [(a, 0), (o, output_offset)].into_iter().collect();
        layout.widths = [(a, 100), (o, 1)].into_iter().collect();
        layout.is_4states = [(a, four_state), (o, false)].into_iter().collect();
        layout.total_size = state_size;
        layout.working_base_offset = state_size;
        layout.sparse_base_offset = state_size;
        layout.merged_total_size = state_size;
        layout.triggered_bits_offset = state_size;
        layout.scratch_base_offset = state_size;
        let mut function = lower_execution_unit(&unit, &layout, four_state);
        mir_legalize::legalize(&mut function);
        mir_opt::optimize(&mut function);
        let allocation = regalloc::run_regalloc(&mut function).unwrap();
        mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
        function.verify();
        let emitted = emit::emit(
            &function,
            &allocation.assignment,
            allocation.spill_frame_size,
        )
        .unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let mut state = vec![0u8; state_size];
        state[12] = 0xf0;
        if four_state {
            state[25] = 0xf0;
            state[26] = 6;
            state[28] = 0xff;
        } else {
            state[13] = 6;
            state[15] = 0xff;
        }
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state[output_offset] & 1, 1, "four_state={four_state}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn wide_value_invariant_validation_scales_with_values() {
    const COUNT: usize = 128;
    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: (0..COUNT)
                    .map(|i| {
                        SIRInstruction::Imm(
                            RegisterId(i),
                            SIRValue::new_four_state(BigUint::from(i), BigUint::default()),
                        )
                    })
                    .collect(),
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: (0..COUNT)
            .map(|i| (RegisterId(i), RegisterType::Logic { width: 65 }))
            .collect(),
    };
    let (_, checks) = lower_execution_unit_counting_verifications(
        &unit,
        &empty_layout(),
        false,
        &crate::NativeDiagnostics::default(),
    );
    assert!(
        checks >= COUNT,
        "the invariant must still be checked: {checks}"
    );
    assert!(
        checks <= 2 * COUNT,
        "repeated whole-map validation: {checks}"
    );
}

#[test]
fn planes_round_trip_run_time_four_state_values() {
    for width in [64usize, 128, 192] {
        for four_state in [false, true] {
            let [a, p, b] = [0, 1, 2].map(|id| AbsoluteAddr {
                instance_id: InstanceId(0),
                var_id: VarId(id),
            });
            let address = |a| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, a);
            let [loaded, planes, back] = std::array::from_fn(RegisterId);
            let unit = ExecutionUnit {
                entry_block_id: SirBlockId(0),
                blocks: [(
                    SirBlockId(0),
                    BasicBlock {
                        id: SirBlockId(0),
                        params: vec![],
                        instructions: vec![
                            SIRInstruction::Load(loaded, address(a), SIROffset::Static(0), width),
                            SIRInstruction::Unary(planes, UnaryOp::ToPlanes, loaded),
                            SIRInstruction::Store(
                                address(p),
                                SIROffset::Static(0),
                                2 * width,
                                planes,
                                vec![],
                                vec![],
                            ),
                            SIRInstruction::Unary(back, UnaryOp::FromPlanes, planes),
                            SIRInstruction::Store(
                                address(b),
                                SIROffset::Static(0),
                                width,
                                back,
                                vec![],
                                vec![],
                            ),
                        ],
                        terminator: SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map: [
                    (loaded, RegisterType::Logic { width }),
                    (
                        planes,
                        RegisterType::Bit {
                            width: 2 * width,
                            signed: false,
                        },
                    ),
                    (back, RegisterType::Logic { width }),
                ]
                .into_iter()
                .collect(),
            };
            unit.verify();
            let bytes = width / 8;
            let planes_of = |is_4state: bool| if is_4state && four_state { 2 } else { 1 };
            let (a_offset, p_offset) = (0, bytes * planes_of(true));
            let b_offset = p_offset + 2 * bytes;
            let state_size = b_offset + bytes * planes_of(true);
            let mut layout = empty_layout();
            layout.four_state = four_state;
            layout.offsets = [(a, a_offset), (p, p_offset), (b, b_offset)]
                .into_iter()
                .collect();
            layout.widths = [(a, width), (p, 2 * width), (b, width)]
                .into_iter()
                .collect();
            layout.is_4states = [(a, four_state), (p, false), (b, four_state)]
                .into_iter()
                .collect();
            layout.total_size = state_size;
            layout.working_base_offset = state_size;
            layout.sparse_base_offset = state_size;
            layout.merged_total_size = state_size;
            layout.triggered_bits_offset = state_size;
            layout.scratch_base_offset = state_size;
            let mut function = lower_execution_unit(&unit, &layout, four_state);
            mir_legalize::legalize(&mut function);
            mir_opt::optimize(&mut function);
            let allocation = regalloc::run_regalloc(&mut function).unwrap();
            mir_opt::post_regalloc_peephole(&mut function, &allocation.assignment);
            function.verify();
            let emitted = emit::emit(
                &function,
                &allocation.assignment,
                allocation.spill_frame_size,
            )
            .unwrap();
            let jit = JitCode::new(&emitted.code).unwrap();
            let all = (BigUint::from(1u8) << width) - 1u8;
            // X where both planes are set, Z where only the mask is.
            let value =
                BigUint::parse_bytes(b"f0e1d2c3b4a5968778695a4b3c2d1e0f", 16).unwrap() & &all;
            let mask =
                BigUint::parse_bytes(b"00ff00000000f00f8000000000000003", 16).unwrap() & &all;
            let mut state = vec![0u8; state_size];
            let put = |state: &mut Vec<u8>, at: usize, bits: &BigUint| {
                let le = bits.to_bytes_le();
                state[at..at + le.len()].copy_from_slice(&le);
            };
            put(&mut state, a_offset, &value);
            if four_state {
                put(&mut state, a_offset + bytes, &mask);
            }
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let read = |at: usize, count: usize| BigUint::from_bytes_le(&state[at..at + count]);
            let mask = if four_state { mask } else { BigUint::default() };
            let case = format!("width={width} four_state={four_state}");
            assert_eq!(
                read(p_offset, 2 * bytes),
                (&mask << width) | &value,
                "{case}"
            );
            assert_eq!(read(b_offset, bytes), value, "{case}");
            if four_state {
                assert_eq!(read(b_offset + bytes, bytes), mask, "{case}");
            }
        }
    }
}

#[test]
fn wide_phi_preserves_high_mask_on_each_incoming_edge() {
    let address = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId::default(),
    };
    let state = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address);
    let condition = RegisterId(0);
    let known = RegisterId(1);
    let unknown = RegisterId(2);
    let joined = RegisterId(3);
    let width = 137;
    let wide = RegisterType::Logic { width };
    let high_mask = 1u64 << 5;
    let entry = SirBlockId(0);
    let alternate = SirBlockId(1);
    let join = SirBlockId(2);
    let unit = ExecutionUnit {
        entry_block_id: entry,
        register_map: HashMap::from_iter([
            (
                condition,
                RegisterType::Bit {
                    width: 1,
                    signed: false,
                },
            ),
            (known, wide.clone()),
            (unknown, wide.clone()),
            (joined, wide),
        ]),
        blocks: HashMap::from_iter([
            (
                entry,
                BasicBlock {
                    id: entry,
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Load(condition, state, SIROffset::Static(0), 1),
                        SIRInstruction::Load(known, state, SIROffset::Static(21), width),
                    ],
                    terminator: SIRTerminator::Branch {
                        cond: condition,
                        true_block: (join, vec![known]),
                        false_block: (alternate, vec![]),
                    },
                },
            ),
            (
                alternate,
                BasicBlock {
                    id: alternate,
                    params: vec![],
                    instructions: vec![SIRInstruction::Imm(
                        unknown,
                        SIRValue::new_four_state(0u128, BigUint::from(high_mask) << 128usize),
                    )],
                    terminator: SIRTerminator::Jump(join, vec![unknown]),
                },
            ),
            (
                join,
                BasicBlock {
                    id: join,
                    params: vec![joined],
                    instructions: vec![SIRInstruction::Store(
                        state,
                        SIROffset::Static(21),
                        width,
                        joined,
                        vec![],
                        vec![],
                    )],
                    terminator: SIRTerminator::Return,
                },
            ),
        ]),
    };
    unit.verify();
    let mut layout = empty_layout();
    layout.four_state = true;
    layout.offsets.insert(address, 0);
    layout.widths.insert(address, 198);
    layout.is_4states.insert(address, false);
    let function = lower_execution_unit(&unit, &layout, true);
    crate::native::mir_verify::verify_function(&function).unwrap();
    let join = function
        .blocks
        .iter()
        .find(|block| block.id == BlockId(2))
        .unwrap();
    // Three value words, followed by their three mask words.
    assert_eq!(join.phis.len(), 6);
    let high_mask_phi = &join.phis[5];
    for &(pred, mask) in &high_mask_phi.sources {
        let expected = if pred == BlockId(0) { 0 } else { high_mask };
        assert!(
            matches!(function.spill_desc(mask).unwrap().kind, SpillKind::Remat { value } if value == expected)
        );
    }
}
