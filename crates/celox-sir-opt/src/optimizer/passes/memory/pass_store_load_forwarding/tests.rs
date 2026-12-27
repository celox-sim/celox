use super::*;
use crate::ir::{InstanceId, STABLE_REGION};
use celox_design::StateObjectId as VarId;

fn address() -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr {
        region: STABLE_REGION,
        instance_id: InstanceId(0),
        var_id: VarId::default(),
    }
}

fn bit(width: usize) -> RegisterType {
    RegisterType::Bit {
        width,
        signed: false,
    }
}

/// Whether the load after `Store(address, 42); Call; Load(address)`
/// survives store-load forwarding, for a call whose callee writes
/// `written`.
fn load_survives_call_writing(written: Vec<RegionedAbsoluteAddr>) -> bool {
    let mut builder = celox_sir::SIRBuilder::new();
    let before = builder.alloc_bit(8, false);
    let after = builder.alloc_bit(8, false);
    let frame = builder.alloc_bit(32, false);
    builder.emit(SIRInstruction::Imm(before, SIRValue::new(42u8)));
    builder.emit(SIRInstruction::Imm(frame, SIRValue::new(0u8)));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(0),
        8,
        before,
        Vec::new(),
        Vec::new(),
    ));
    builder.emit(SIRInstruction::Call {
        function: celox_sir::FunctionId(0),
        frame,
        args: Vec::new(),
        outputs: Vec::new(),
        dst: None,
        effects: std::sync::Arc::new(celox_sir::CallEffects {
            writes: written,
            ..Default::default()
        }),
    });
    builder.emit(SIRInstruction::Load(
        after,
        address(),
        SIROffset::Static(0),
        8,
    ));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(8),
        8,
        after,
        Vec::new(),
        Vec::new(),
    ));
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    let mut unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    StoreLoadForwardingPass.run(&mut unit, &PassOptions::default());
    unit.verify_result().unwrap();
    unit.blocks
        .values()
        .flat_map(|b| &b.instructions)
        .any(|inst| matches!(inst, SIRInstruction::Load(dst, ..) if *dst == after))
}

#[test]
fn a_call_invalidates_the_stores_its_callee_writes() {
    assert!(load_survives_call_writing(vec![address()]));
    let other = RegionedAbsoluteAddr {
        var_id: VarId(1),
        ..address()
    };
    assert!(!load_survives_call_writing(vec![other]));
}

#[test]
fn native_kernel_call_invalidates_prior_state_stores() {
    let mut builder = celox_sir::SIRBuilder::new();
    let before = builder.alloc_bit(8, false);
    let after = builder.alloc_bit(8, false);
    builder.emit(SIRInstruction::Imm(before, SIRValue::new(42u8)));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(0),
        8,
        before,
        Vec::new(),
        Vec::new(),
    ));
    builder.emit(SIRInstruction::ExternCall {
        dst: None,
        func: celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG,
        args: Vec::new(),
    });
    builder.emit(SIRInstruction::Load(
        after,
        address(),
        SIROffset::Static(0),
        8,
    ));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(8),
        8,
        after,
        Vec::new(),
        Vec::new(),
    ));
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    let mut unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    StoreLoadForwardingPass.run(&mut unit, &PassOptions::default());
    unit.verify_result().unwrap();
    assert!(
        unit.blocks
            .values()
            .flat_map(|b| &b.instructions)
            .any(|inst| matches!(inst, SIRInstruction::Load(dst, ..) if *dst == after))
    );
    let saved = unit.clone();
    super::super::pass_eliminate_working_round_trip::eliminate_working_round_trip(&mut unit, &[]);
    assert_eq!(unit.blocks, saved.blocks);
    assert!(
        !super::super::pass_global_store_load_forwarding::promote_eval_apply_working_round_trips(
            &mut unit
        )
    );
    assert_eq!(unit.blocks, saved.blocks);
}

#[test]
fn removes_deep_dead_producer_chain_and_preserves_live_store() {
    let mut instructions = vec![
        SIRInstruction::Imm(RegisterId(0), SIRValue::new(3u8)),
        SIRInstruction::Load(RegisterId(1), address(), SIROffset::Static(0), 8),
    ];
    for register in 2..8194 {
        instructions.push(SIRInstruction::Binary(
            RegisterId(register),
            RegisterId(register - 1),
            BinaryOp::Add,
            RegisterId(0),
        ));
    }
    instructions.push(SIRInstruction::Store(
        address(),
        SIROffset::Static(0),
        8,
        RegisterId(0),
        Vec::new(),
        Vec::new(),
    ));
    let mut eu = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [(
            BlockId(0),
            BasicBlock {
                id: BlockId(0),
                params: Vec::new(),
                instructions,
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: (0..8194)
            .map(|register| (RegisterId(register), bit(8)))
            .collect(),
    };
    StoreLoadForwardingPass.run(&mut eu, &PassOptions::default());
    eu.verify();
    assert_eq!(
        eu.blocks[&BlockId(0)].instructions,
        vec![
            SIRInstruction::Imm(RegisterId(0), SIRValue::new(3u8)),
            SIRInstruction::Store(
                address(),
                SIROffset::Static(0),
                8,
                RegisterId(0),
                Vec::new(),
                Vec::new()
            ),
        ]
    );
    assert_eq!(eu.register_map.len(), 1);
}

#[test]
fn does_not_forward_a_truncated_store_as_a_wider_source_register() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(0), 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(64)),
        (RegisterId(1), bit(32)),
        (RegisterId(2), bit(32)),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(1), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn forwards_a_store_when_source_and_load_types_match() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(0), 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(32)),
        (RegisterId(1), bit(32)),
        (RegisterId(2), bit(32)),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(0), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn forwards_packed_elements_as_an_exact_logical_range() {
    let addr = address();
    let packed = SIROffset::PackedElements {
        bit_offset: 0,
        element_width: 1,
    };
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            packed.clone(),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, packed, 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(32)),
        (RegisterId(1), bit(32)),
        (RegisterId(2), bit(32)),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(0), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn slices_a_static_element_load_from_a_packed_store() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::PackedElements {
                bit_offset: 0,
                element_width: 8,
            },
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(8), 8),
        SIRInstruction::Store(
            address(),
            SIROffset::Static(40),
            8,
            RegisterId(1),
            Vec::new(),
            Vec::new(),
        ),
    ];
    let register_map = [(RegisterId(0), bit(32)), (RegisterId(1), bit(8))]
        .into_iter()
        .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert_eq!(
        instructions[1],
        SIRInstruction::Slice(RegisterId(1), RegisterId(0), 8, 8)
    );
}

#[test]
fn forwards_unsigned_bit_to_logic_in_two_state_mode() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(0), 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(32)),
        (RegisterId(1), RegisterType::Logic { width: 32 }),
        (RegisterId(2), RegisterType::Logic { width: 32 }),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(0), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn preserves_bit_to_logic_round_trip_in_four_state_mode() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(0), 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(32)),
        (RegisterId(1), RegisterType::Logic { width: 32 }),
        (RegisterId(2), RegisterType::Logic { width: 32 }),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, true);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(1), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn preserves_four_state_one_bit_reductions() {
    for operation in [UnaryOp::And, UnaryOp::Or, UnaryOp::Xor] {
        let mut instructions = vec![
            SIRInstruction::Unary(RegisterId(1), operation, RegisterId(0)),
            SIRInstruction::Unary(RegisterId(2), UnaryOp::ToTwoState, RegisterId(1)),
        ];
        let register_map = [
            (RegisterId(0), RegisterType::Logic { width: 1 }),
            (RegisterId(1), RegisterType::Logic { width: 1 }),
            (RegisterId(2), bit(1)),
        ]
        .into_iter()
        .collect();

        forward_and_simplify(&mut instructions, &register_map, true);

        assert_eq!(
            instructions[1],
            SIRInstruction::Unary(RegisterId(2), UnaryOp::ToTwoState, RegisterId(1),)
        );
    }
}

#[test]
fn folds_two_state_double_boolean_negation() {
    let mut instructions = vec![
        SIRInstruction::Unary(RegisterId(1), UnaryOp::LogicNot, RegisterId(0)),
        SIRInstruction::Unary(RegisterId(2), UnaryOp::LogicNot, RegisterId(1)),
        SIRInstruction::Unary(RegisterId(3), UnaryOp::ToTwoState, RegisterId(2)),
        SIRInstruction::Store(
            address(),
            SIROffset::Static(0),
            1,
            RegisterId(3),
            Vec::new(),
            Vec::new(),
        ),
    ];
    let register_map = [
        (RegisterId(0), RegisterType::Logic { width: 1 }),
        (RegisterId(1), RegisterType::Logic { width: 1 }),
        (RegisterId(2), RegisterType::Logic { width: 1 }),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert_eq!(
        instructions[2],
        SIRInstruction::Unary(RegisterId(3), UnaryOp::ToTwoState, RegisterId(0))
    );
}

#[test]
fn folds_complemented_boolean_partition() {
    let mut instructions = vec![
        SIRInstruction::Unary(RegisterId(2), UnaryOp::LogicNot, RegisterId(1)),
        SIRInstruction::Binary(RegisterId(3), RegisterId(0), BinaryOp::And, RegisterId(1)),
        SIRInstruction::Binary(RegisterId(4), RegisterId(0), BinaryOp::And, RegisterId(2)),
        SIRInstruction::Binary(RegisterId(5), RegisterId(3), BinaryOp::Or, RegisterId(4)),
        SIRInstruction::Store(
            address(),
            SIROffset::Static(0),
            1,
            RegisterId(5),
            Vec::new(),
            Vec::new(),
        ),
    ];
    let register_map = (0..=5)
        .map(|register| (RegisterId(register), bit(1)))
        .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[4],
        SIRInstruction::Store(_, _, 1, RegisterId(0), _, _)
    ));
}

#[test]
fn mux_uses_the_original_one_bit_selector_in_two_state_mode() {
    let r = RegisterId;
    let logic = RegisterType::Logic { width: 1 };
    let registers = (0..8)
        .map(|i| (r(i), if i == 4 { bit(1) } else { logic.clone() }))
        .collect();
    let original = vec![
        SIRInstruction::Unary(r(3), UnaryOp::BitNot, r(0)),
        SIRInstruction::Unary(r(4), UnaryOp::ToTwoState, r(3)),
        SIRInstruction::Binary(r(5), r(1), BinaryOp::LogicAnd, r(4)),
        SIRInstruction::Binary(r(6), r(0), BinaryOp::And, r(2)),
        SIRInstruction::Binary(r(7), r(5), BinaryOp::LogicOr, r(6)),
    ];
    let mut two_state = original.clone();
    forward_and_simplify(&mut two_state, &registers, false);
    assert_eq!(two_state[3], original[3]);
    assert_eq!(two_state[4], SIRInstruction::Mux(r(7), r(0), r(2), r(1)));

    let mut four_state = original.clone();
    forward_and_simplify(&mut four_state, &registers, true);
    assert_eq!(four_state, original);

    let mut mux = vec![
        original[0].clone(),
        original[1].clone(),
        SIRInstruction::Mux(r(7), r(4), r(1), r(2)),
    ];
    forward_and_simplify(&mut mux, &registers, false);
    assert_eq!(mux[2], SIRInstruction::Mux(r(7), r(0), r(2), r(1)));
}

#[test]
fn applies_boolean_aliases_to_dominated_blocks_before_dce() {
    let register_map = (0..=2)
        .map(|register| (RegisterId(register), bit(1)))
        .collect();
    let mut eu = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [
            (
                BlockId(0),
                BasicBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instructions: vec![
                        SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8)),
                        SIRInstruction::Unary(RegisterId(1), UnaryOp::LogicNot, RegisterId(0)),
                        SIRInstruction::Unary(RegisterId(2), UnaryOp::LogicNot, RegisterId(1)),
                    ],
                    terminator: SIRTerminator::Jump(BlockId(1), Vec::new()),
                },
            ),
            (
                BlockId(1),
                BasicBlock {
                    id: BlockId(1),
                    params: Vec::new(),
                    instructions: vec![SIRInstruction::Store(
                        address(),
                        SIROffset::Static(0),
                        1,
                        RegisterId(2),
                        Vec::new(),
                        Vec::new(),
                    )],
                    terminator: SIRTerminator::Return,
                },
            ),
        ]
        .into_iter()
        .collect(),
        register_map,
    };

    StoreLoadForwardingPass.run(&mut eu, &PassOptions::default());

    eu.verify();
    assert_eq!(
        eu.blocks[&BlockId(0)].instructions,
        vec![SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8))]
    );
    assert!(matches!(
        eu.blocks[&BlockId(1)].instructions.as_slice(),
        [SIRInstruction::Store(_, _, 1, RegisterId(0), _, _)]
    ));
}

#[test]
fn resolves_cross_block_transitive_aliases_in_all_terminator_uses() {
    for four_state in [false, true] {
        for kind in 0..3 {
            let (terminator, expected) = match kind {
                0 => (
                    SIRTerminator::Jump(BlockId(2), vec![RegisterId(2)]),
                    SIRTerminator::Jump(BlockId(2), vec![RegisterId(0)]),
                ),
                1 => (
                    SIRTerminator::Branch {
                        cond: RegisterId(2),
                        true_block: (BlockId(2), vec![RegisterId(2)]),
                        false_block: (BlockId(3), vec![RegisterId(1)]),
                    },
                    SIRTerminator::Branch {
                        cond: RegisterId(0),
                        true_block: (BlockId(2), vec![RegisterId(0)]),
                        false_block: (BlockId(3), vec![RegisterId(0)]),
                    },
                ),
                _ => (
                    SIRTerminator::Switch {
                        selector: RegisterId(2),
                        cases: vec![SIRSwitchCase {
                            value: 1u8.into(),
                            target: BlockId(2),
                        }],
                        default: BlockId(3),
                    },
                    SIRTerminator::Switch {
                        selector: RegisterId(0),
                        cases: vec![SIRSwitchCase {
                            value: 1u8.into(),
                            target: BlockId(2),
                        }],
                        default: BlockId(3),
                    },
                ),
            };
            let mut blocks = vec![
                BasicBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instructions: vec![
                        SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8)),
                        SIRInstruction::Unary(RegisterId(1), UnaryOp::Ident, RegisterId(0)),
                    ],
                    terminator: SIRTerminator::Jump(BlockId(1), Vec::new()),
                },
                BasicBlock {
                    id: BlockId(1),
                    params: Vec::new(),
                    instructions: vec![SIRInstruction::Unary(
                        RegisterId(2),
                        UnaryOp::Ident,
                        RegisterId(1),
                    )],
                    terminator,
                },
            ];
            for target in 2..=if kind == 0 { 2 } else { 3 } {
                let parameter = RegisterId(target + 1);
                let params = if kind == 2 {
                    Vec::new()
                } else {
                    vec![parameter]
                };
                blocks.push(BasicBlock {
                    id: BlockId(target),
                    params,
                    instructions: vec![SIRInstruction::Store(
                        address(),
                        SIROffset::Static(0),
                        1,
                        if kind == 2 { RegisterId(2) } else { parameter },
                        Vec::new(),
                        Vec::new(),
                    )],
                    terminator: SIRTerminator::Return,
                });
            }
            let mut eu = ExecutionUnit {
                entry_block_id: BlockId(0),
                blocks: blocks.into_iter().map(|block| (block.id, block)).collect(),
                register_map: (0..5)
                    .map(|register| (RegisterId(register), bit(1)))
                    .collect(),
            };
            eu.verify();
            StoreLoadForwardingPass.run(
                &mut eu,
                &PassOptions {
                    four_state,
                    ..PassOptions::default()
                },
            );
            eu.verify();
            assert_eq!(eu.blocks[&BlockId(1)].terminator, expected);
            assert!(!eu.register_map.contains_key(&RegisterId(1)));
            assert!(!eu.register_map.contains_key(&RegisterId(2)));
        }
    }
}

#[test]
fn keeps_wide_reductions_and_signed_one_bit_sources() {
    let mut instructions = vec![
        SIRInstruction::Unary(RegisterId(1), UnaryOp::Or, RegisterId(0)),
        SIRInstruction::Unary(RegisterId(3), UnaryOp::Or, RegisterId(2)),
        SIRInstruction::Binary(RegisterId(5), RegisterId(1), BinaryOp::Or, RegisterId(3)),
    ];
    let register_map = [
        (RegisterId(0), RegisterType::Logic { width: 2 }),
        (RegisterId(1), RegisterType::Logic { width: 1 }),
        (
            RegisterId(2),
            RegisterType::Bit {
                width: 1,
                signed: true,
            },
        ),
        (RegisterId(3), bit(1)),
        (RegisterId(5), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert_eq!(
        instructions[0],
        SIRInstruction::Unary(RegisterId(1), UnaryOp::Or, RegisterId(0))
    );
    assert_eq!(
        instructions[1],
        SIRInstruction::Unary(RegisterId(3), UnaryOp::Or, RegisterId(2))
    );
}

#[test]
fn does_not_forward_a_signed_bit_as_an_unsigned_logic_value() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(0), 32),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (
            RegisterId(0),
            RegisterType::Bit {
                width: 32,
                signed: true,
            },
        ),
        (RegisterId(1), RegisterType::Logic { width: 32 }),
        (RegisterId(2), RegisterType::Logic { width: 32 }),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(
        instructions[2],
        SIRInstruction::Binary(_, RegisterId(1), BinaryOp::Eq, RegisterId(2))
    ));
}

#[test]
fn forwards_a_contained_load_as_a_slice() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            64,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(1), addr, SIROffset::Static(16), 16),
        SIRInstruction::Binary(RegisterId(3), RegisterId(1), BinaryOp::Eq, RegisterId(2)),
    ];
    let register_map = [
        (RegisterId(0), bit(64)),
        (RegisterId(1), bit(16)),
        (RegisterId(2), bit(16)),
        (RegisterId(3), bit(1)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert_eq!(
        instructions[1],
        SIRInstruction::Slice(RegisterId(1), RegisterId(0), 16, 16)
    );
}

#[test]
fn overlapping_store_invalidates_a_containing_definition() {
    let addr = address();
    let mut instructions = vec![
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            64,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Store(
            addr,
            SIROffset::Static(8),
            8,
            RegisterId(1),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(2), addr, SIROffset::Static(16), 16),
    ];
    let register_map = [
        (RegisterId(0), bit(64)),
        (RegisterId(1), bit(8)),
        (RegisterId(2), bit(16)),
    ]
    .into_iter()
    .collect();

    forward_and_simplify(&mut instructions, &register_map, false);

    assert!(matches!(instructions[2], SIRInstruction::Load(..)));
}

#[test]
fn recovers_boolean_selection_only_for_known_two_state_in_four_state_mode() {
    let k_s = address();
    let k_a = RegionedAbsoluteAddr {
        var_id: VarId(1),
        ..k_s
    };
    let k_b = RegionedAbsoluteAddr {
        var_id: VarId(2),
        ..k_s
    };
    let x_s = RegionedAbsoluteAddr {
        var_id: VarId(3),
        ..k_s
    };
    let x_a = RegionedAbsoluteAddr {
        var_id: VarId(4),
        ..k_s
    };
    let x_b = RegionedAbsoluteAddr {
        var_id: VarId(5),
        ..k_s
    };

    let mut builder = celox_sir::SIRBuilder::new();
    // Known 2-state: (k_s & k_a) | (!k_s & k_b) -> Mux(k_s, k_a, k_b)
    let rs = builder.alloc_bit(1, false);
    let ra = builder.alloc_bit(1, false);
    let rb = builder.alloc_bit(1, false);
    let rns = builder.alloc_bit(1, false);
    let r1 = builder.alloc_bit(1, false);
    let r2 = builder.alloc_bit(1, false);
    let r_out_k = builder.alloc_bit(1, false);
    builder.emit(SIRInstruction::Load(rs, k_s, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Load(ra, k_a, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Load(rb, k_b, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Unary(rns, UnaryOp::LogicNot, rs));
    builder.emit(SIRInstruction::Binary(r1, rs, BinaryOp::And, ra));
    builder.emit(SIRInstruction::Binary(r2, rns, BinaryOp::And, rb));
    builder.emit(SIRInstruction::Binary(r_out_k, r1, BinaryOp::Or, r2));

    // Non-K 4-state: (x_s & x_a) | (!x_s & x_b) must NOT turn into Mux
    let xs = builder.alloc_logic(1);
    let xa = builder.alloc_logic(1);
    let xb = builder.alloc_logic(1);
    let xns = builder.alloc_logic(1);
    let x1 = builder.alloc_logic(1);
    let x2 = builder.alloc_logic(1);
    let r_out_x = builder.alloc_logic(1);
    builder.emit(SIRInstruction::Load(xs, x_s, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Load(xa, x_a, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Load(xb, x_b, SIROffset::Static(0), 1));
    builder.emit(SIRInstruction::Unary(xns, UnaryOp::LogicNot, xs));
    builder.emit(SIRInstruction::Binary(x1, xs, BinaryOp::And, xa));
    builder.emit(SIRInstruction::Binary(x2, xns, BinaryOp::And, xb));
    builder.emit(SIRInstruction::Binary(r_out_x, x1, BinaryOp::Or, x2));

    builder.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![r_out_k, r_out_x],
    });
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    let mut unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };

    let mut known = crate::HashSet::default();
    known.insert(k_s.absolute_addr());
    known.insert(k_a.absolute_addr());
    known.insert(k_b.absolute_addr());
    let opts = PassOptions {
        four_state: true,
        known_two_state_objects: Some(std::sync::Arc::new(known)),
        ..PassOptions::default()
    };
    StoreLoadForwardingPass.run(&mut unit, &opts);
    unit.verify_result().unwrap();

    let insts = &unit.blocks[&BlockId(0)].instructions;
    assert!(
        insts.iter().any(|i| matches!(
            i,
            SIRInstruction::Mux(r, s, a, b) if *r == r_out_k && *s == rs && *a == ra && *b == rb
        )),
        "K boolean selection should recover to Mux in mixed 4-state mode: {insts:?}"
    );
    assert!(
        !insts
            .iter()
            .any(|i| matches!(i, SIRInstruction::Mux(r, ..) if *r == r_out_x)),
        "non-K 4-state boolean selection must not become Mux: {insts:?}"
    );
}

#[test]
fn an_overflowing_load_is_not_contained_at_a_saturated_end() {
    let mut builder = celox_sir::SIRBuilder::new();
    let src = builder.alloc_logic(8);
    let dst = builder.alloc_logic(2);
    builder.emit(SIRInstruction::Imm(src, SIRValue::new(42u8)));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(usize::MAX - 8),
        8,
        src,
        vec![],
        vec![],
    ));
    builder.emit(SIRInstruction::Load(
        dst,
        address(),
        SIROffset::Static(usize::MAX - 1),
        2,
    ));
    builder.emit(SIRInstruction::Store(
        address(),
        SIROffset::Static(0),
        2,
        dst,
        vec![],
        vec![],
    ));
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    let mut unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    unit.verify_result().unwrap();
    StoreLoadForwardingPass.run(&mut unit, &PassOptions::default());
    unit.verify_result().unwrap();
    assert!(
        unit.blocks[&BlockId(0)]
            .instructions
            .iter()
            .any(|i| matches!(
                i, SIRInstruction::Load(d, ..) if *d == dst
            ))
    );
}
