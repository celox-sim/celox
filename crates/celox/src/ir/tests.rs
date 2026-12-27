use super::*;

#[test]
fn exact_zero_analysis_collapses_repeated_concat_dependencies() {
    let zero = RegisterId(0);
    let wide_zero = RegisterId(1);
    let sliced_zero = RegisterId(2);
    let nonzero = RegisterId(3);
    let mixed = RegisterId(4);
    let eu: ExecutionUnit<()> = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [(
            BlockId(0),
            BasicBlock {
                id: BlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Imm(zero, SIRValue::new(0u8)),
                    SIRInstruction::Concat(wide_zero, vec![zero; 4096]),
                    SIRInstruction::Slice(sliced_zero, wide_zero, 0, 64),
                    SIRInstruction::Imm(nonzero, SIRValue::new(1u8)),
                    SIRInstruction::Concat(mixed, vec![zero, nonzero]),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: HashMap::default(),
    };

    let zeros = collect_exact_zero_registers(&eu, [sliced_zero, mixed]);
    assert!(zeros.contains(&zero));
    assert!(zeros.contains(&wide_zero));
    assert!(zeros.contains(&sliced_zero));
    assert!(!zeros.contains(&nonzero));
    assert!(!zeros.contains(&mixed));
}

#[test]
fn test_sirvalue_display() {
    let val = SIRValue::new(42u64);
    let display = format!("{}", val);
    assert!(display.contains("SIRValue"));
    assert!(display.contains("0x2a")); // 42 in hex
}

#[test]
fn test_absoluteaddr_display() {
    let addr = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: celox_design::StateObjectId(0),
    };
    let display = format!("{}", addr);
    assert!(display.contains("AbsoluteAddr"));
    assert!(display.contains("inst0"));
    assert!(display.contains("state0"));
}

#[test]
fn test_instanceid_display() {
    let id = InstanceId(42);
    let display = format!("{}", id);
    assert_eq!(display, "inst42");
}

#[test]
fn test_binaryop_display() {
    assert_eq!(format!("{}", BinaryOp::Add), "Add");
    assert_eq!(format!("{}", BinaryOp::Sub), "Sub");
    assert_eq!(format!("{}", BinaryOp::Mul), "Mul");
    assert_eq!(format!("{}", BinaryOp::Xor), "Xor");
}

#[test]
fn test_unaryop_display() {
    assert_eq!(format!("{}", UnaryOp::Minus), "Minus");
    assert_eq!(format!("{}", UnaryOp::LogicNot), "LogicNot");
    assert_eq!(format!("{}", UnaryOp::BitNot), "BitNot");
    assert_eq!(format!("{}", UnaryOp::PopCount), "PopCount");
    assert_eq!(
        format!("{}", UnaryOp::CountLeadingZeros),
        "CountLeadingZeros"
    );
    assert_eq!(
        format!("{}", UnaryOp::CountTrailingZeros),
        "CountTrailingZeros"
    );
}

#[test]
fn bit_count_result_width_represents_operand_width() {
    for (operand_width, expected) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 2),
        (8, 4),
        (usize::MAX, usize::BITS as usize),
    ] {
        for op in [
            UnaryOp::PopCount,
            UnaryOp::CountLeadingZeros,
            UnaryOp::CountTrailingZeros,
        ] {
            assert_eq!(op.result_width(operand_width), expected, "{op}");
        }
    }
}

#[test]
fn bit_count_unary_ops_roundtrip_through_serde() {
    for op in [
        UnaryOp::PopCount,
        UnaryOp::CountLeadingZeros,
        UnaryOp::CountTrailingZeros,
    ] {
        let encoded = serde_json::to_string(&op).unwrap();
        let decoded: UnaryOp = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, op);
    }
}

#[test]
fn test_sirinstruction_display() {
    // Test Imm instruction
    let imm: SIRInstruction<i32> = SIRInstruction::Imm(RegisterId(0), SIRValue::new(42u64));
    let imm_display = format!("{}", imm);
    assert!(imm_display.contains("r0"));
    assert!(imm_display.contains("SIRValue"));

    // Test Binary instruction
    let binary: SIRInstruction<i32> =
        SIRInstruction::Binary(RegisterId(0), RegisterId(1), BinaryOp::Add, RegisterId(2));
    let binary_display = format!("{}", binary);
    assert!(binary_display.contains("r0"));
    assert!(binary_display.contains("r1"));
    assert!(binary_display.contains("r2"));
    assert!(binary_display.contains("Add"));

    // Test Unary instruction
    let unary: SIRInstruction<i32> =
        SIRInstruction::Unary(RegisterId(0), UnaryOp::Minus, RegisterId(1));
    let unary_display = format!("{}", unary);
    assert!(unary_display.contains("r0"));
    assert!(unary_display.contains("r1"));
    assert!(unary_display.contains("Minus"));
}

#[test]
fn test_sirterminator_display() {
    // Test Jump
    let jump = SIRTerminator::Jump(BlockId(1), vec![RegisterId(0), RegisterId(1)]);
    let jump_display = format!("{}", jump);
    assert!(jump_display.contains("Jump"));
    assert!(jump_display.contains("b1"));

    // Test Return
    let ret = SIRTerminator::Return;
    let ret_display = format!("{}", ret);
    assert_eq!(ret_display, "Return");

    // Test Branch
    let branch = SIRTerminator::Branch {
        cond: RegisterId(0),
        true_block: (BlockId(1), vec![]),
        false_block: (BlockId(2), vec![]),
    };
    let branch_display = format!("{}", branch);
    assert!(branch_display.contains("Branch"));
    assert!(branch_display.contains("b1"));
    assert!(branch_display.contains("b2"));
}

#[test]
fn test_basicblock_display() {
    let _block: BasicBlock<i32> = BasicBlock {
        id: BlockId(0),
        params: vec![RegisterId(0), RegisterId(1)],
        instructions: vec![
            SIRInstruction::Imm(RegisterId(2), SIRValue::new(42u64)),
            SIRInstruction::Binary(RegisterId(3), RegisterId(0), BinaryOp::Add, RegisterId(2)),
        ],
        terminator: SIRTerminator::Return,
    };

    let block_display = format!("{}", _block);
    assert!(block_display.contains("b0:"));
    assert!(block_display.contains("params:"));
    assert!(block_display.contains("r0"));
    assert!(block_display.contains("r1"));
    assert!(block_display.contains("Add"));
    assert!(block_display.contains("Return"));
}

#[test]
fn single_predecessor_inlining_rewrites_dominated_parameter_uses() {
    let mut eu: ExecutionUnit<()> = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [
            BasicBlock {
                id: BlockId(0),
                params: vec![RegisterId(0)],
                instructions: Vec::new(),
                terminator: SIRTerminator::Jump(BlockId(1), vec![RegisterId(0)]),
            },
            BasicBlock {
                id: BlockId(1),
                params: vec![RegisterId(1)],
                instructions: Vec::new(),
                terminator: SIRTerminator::Jump(BlockId(2), Vec::new()),
            },
            BasicBlock {
                id: BlockId(2),
                params: Vec::new(),
                instructions: vec![SIRInstruction::Unary(
                    RegisterId(2),
                    UnaryOp::Ident,
                    RegisterId(1),
                )],
                terminator: SIRTerminator::Return,
            },
        ]
        .into_iter()
        .map(|block| (block.id, block))
        .collect(),
        register_map: (0..3)
            .map(|register| {
                (
                    RegisterId(register),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                )
            })
            .collect(),
    };
    eu.verify_result().unwrap();

    assert!(inline_single_predecessor_jumps(&mut eu).unwrap());
    eu.verify_result().unwrap();
    assert_eq!(eu.blocks.len(), 1);
    assert!(matches!(
        eu.blocks[&BlockId(0)].instructions.as_slice(),
        [SIRInstruction::Unary(
            RegisterId(2),
            UnaryOp::Ident,
            RegisterId(0)
        )]
    ));
}

#[test]
fn single_predecessor_inlining_handles_deep_linear_cfg() {
    const BLOCK_COUNT: usize = 20_000;

    let mut eu: ExecutionUnit<()> = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: (0..BLOCK_COUNT)
            .map(|index| {
                let id = BlockId(index);
                let terminator = if index + 1 == BLOCK_COUNT {
                    SIRTerminator::Return
                } else {
                    SIRTerminator::Jump(BlockId(index + 1), Vec::new())
                };
                (
                    id,
                    BasicBlock {
                        id,
                        params: Vec::new(),
                        instructions: Vec::new(),
                        terminator,
                    },
                )
            })
            .collect(),
        register_map: crate::HashMap::default(),
    };
    eu.verify_result().unwrap();

    assert!(inline_single_predecessor_jumps(&mut eu).unwrap());
    assert_eq!(eu.blocks.len(), 1);
    assert_eq!(eu.blocks[&BlockId(0)].terminator, SIRTerminator::Return);
    eu.verify_result().unwrap();
}

#[cfg(feature = "host-runtime")]
#[test]
fn direct_projection_moves_the_declared_shapes_and_keeps_ambiguous_paths() {
    let mut lookup = FrontendLookup::default();
    let owner = InstanceId(1);
    let path = InstancePath(vec![("lane".to_owned(), 7)]);
    lookup
        .instance_ids
        .insert(InstancePath(vec![]), InstanceId(0));
    lookup.instance_ids.insert(path, owner);
    lookup.indexed_instances.insert(owner);
    for i in [0, 1] {
        lookup.instance_module.insert(InstanceId(i), ModuleId(i));
        lookup
            .module_names
            .insert(ModuleId(i), format!("Module{i}"));
    }
    let info = |id, name: &str| VariableInfo {
        id: SourceVarId(id),
        path: vec![name.to_owned()],
        var_kind: VariableKind::Variable,
        signed: true,
        packed_ranges: vec![(0, 7)],
        packed_dims: vec![8],
        unpacked_ranges: vec![(3, 2)],
        metadata: celox_design::VariableMetadata {
            width: 8,
            is_4state: true,
            kind: celox_design::DomainKind::Other,
            type_kind: celox_design::PortTypeKind::Logic,
            array_dims: vec![2],
            value_kind: Default::default(),
        },
    };
    let addr = |i| AbsoluteAddr {
        instance_id: owner,
        var_id: celox_design::StateObjectId(i),
    };
    let signal = info(17, "data");
    let dims = signal.packed_dims.as_ptr();
    let metadata = signal.metadata.array_dims.as_ptr();
    // The state file still needs the private name. Even an escaped
    // declaration with that spelling must remain unambiguous.
    let mut private = info(6, "$repeat[4]");
    private.hide_direct_path();
    let ordered = vec![
        (addr(0), info(0, "temp")),
        (addr(2), signal),
        (addr(3), info(5, "temp")),
        (addr(4), private),
        (addr(5), info(7, "$repeat[4]")),
    ];
    // A filtered stream may have many imported placeholders. Reserve
    // the space requested for owned variables and later process slots.
    let capacity = ordered.len() + 41;
    let design =
        RuntimeDesign::from_direct(Default::default(), lookup, ordered.into_iter(), capacity)
            .unwrap();
    assert!(design.variables.capacity() >= capacity);
    assert!(design.state_objects.capacity() >= capacity);
    let child = &design.instances[&owner];
    assert_eq!(child.display_path, ["lane[7]"]);
    assert_eq!(
        child.state_addresses(),
        [addr(0), addr(2), addr(3), addr(4), addr(5)]
    );
    assert!(child.resolves_path_to(&["data".into()], addr(2)));
    assert_eq!(child.path_index.get(&vec!["temp".into()]), Some(&None));
    assert_eq!(child.source_variables[&SourceVarId(17)], addr(2));
    assert_eq!(design.get_path(&addr(4)), "lane[7].$repeat[4]");
    assert!(child.resolves_path_to(&["$repeat[4]".into()], addr(5)));
    let data = design.variable(&addr(2)).unwrap();
    assert_eq!(data.packed_dims.as_ptr(), dims);
    assert_eq!(design.state_objects[&addr(2)].array_dims.as_ptr(), metadata);
    assert_eq!(data.unpacked_ranges, [(3, 2)]);
    assert!(
        design.instances[&InstanceId(0)]
            .state_addresses()
            .is_empty()
    );
}

#[cfg(feature = "host-runtime")]
#[test]
fn runtime_validation_reports_omissions_and_duplicate_addresses() {
    let (program, _) = crate::compile_sv_to_sir(
        &[(
            "module Top(input logic d, output logic q); assign q=d; endmodule",
            std::path::Path::new("indexed.sv"),
        )],
        "Top",
        &[],
        &[],
        true,
        &Default::default(),
        None,
        None,
        None,
        None,
        &[],
        &Default::default(),
    )
    .unwrap();
    let mut design = program.runtime.design;
    let first = design.allocate_testbench_logic_slot(5);
    let second = design.allocate_testbench_logic_slot(3);
    assert_eq!(first.instance_id, second.instance_id);
    design.validate().unwrap();
    let edit = |d: &mut RuntimeDesign, replacement: Option<AbsoluteAddr>| {
        let source = d.variables[&second].source_id;
        let owner = Arc::make_mut(&mut d.instances)
            .get_mut(&second.instance_id)
            .unwrap();
        let i = owner.state_addresses.binary_search(&second).unwrap();
        if let Some(address) = replacement {
            owner.state_addresses[i] = address;
        } else {
            owner.state_addresses.remove(i);
            assert_eq!(owner.source_variables.remove(&source), Some(second));
        }
    };
    let mut duplicate = design.clone();
    edit(&mut duplicate, Some(first));
    assert!(
        duplicate
            .validate()
            .unwrap_err()
            .contains("not strictly sorted")
    );
    edit(&mut design, None);
    assert_eq!(
        design.validate(),
        Err(format!(
            "runtime variable {second} is not indexed by instance"
        ))
    );
}

#[cfg(feature = "host-runtime")]
#[test]
fn cloning_the_scheduler_design_shares_source_tables_until_mutation() {
    let (program, _) = crate::compile_sv_to_sir(
        &[(
            "module Top(input logic [7:0] d, output logic [7:0] q); assign q=d; endmodule",
            std::path::Path::new("clone.sv"),
        )],
        "Top",
        &[],
        &[],
        true,
        &Default::default(),
        None,
        None,
        None,
        None,
        &[],
        &Default::default(),
    )
    .unwrap();
    let mut original = program.runtime.design;
    let slot = original.allocate_testbench_logic_slot(72);
    Arc::make_mut(&mut original.semantic)
        .embedded_strings
        .insert(slot, vec![3, 39]);
    original.validate().unwrap();
    let mut copy = original.clone();
    assert!(std::ptr::eq(original.semantic(), copy.semantic()));
    assert!(std::ptr::eq(
        original.variable(&slot).unwrap(),
        copy.variable(&slot).unwrap()
    ));
    let n = original.state_objects.len();
    let clone_slot = copy.allocate_testbench_copy(slot);
    assert_eq!(copy.embedded_strings[&clone_slot], vec![3, 39]);
    assert!(!original.embedded_strings.contains_key(&clone_slot));
    for invalid in [vec![3, 32], vec![45], vec![39, 3]] {
        let mut bad = copy.clone();
        Arc::make_mut(&mut bad.semantic)
            .embedded_strings
            .insert(clone_slot, invalid);
        assert!(
            bad.validate()
                .unwrap_err()
                .contains("invalid string fields")
        );
    }
    copy.name_frame_slot(slot, "other".into());
    assert_eq!(original.state_objects.len(), n);
    assert_eq!(copy.state_objects.len(), n + 1);
    assert!(!original.state_objects.contains_key(&clone_slot));
    assert_eq!(
        copy.state_objects[&clone_slot],
        original.state_objects[&slot]
    );
    assert_ne!(
        original.variable(&slot).unwrap().path,
        copy.variable(&slot).unwrap().path
    );
    original.validate().unwrap();
    copy.validate().unwrap();
}
