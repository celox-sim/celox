use super::*;

#[test]
fn shared_one_bit_inequalities_materialize_as_xor() {
    let addresses = std::array::from_fn::<_, 4, _>(|id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id as u32),
    });
    let address = |i: usize| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addresses[i]);
    let [lhs, rhs, cmp] = std::array::from_fn(RegisterId);
    for op in [BinaryOp::Ne, BinaryOp::NeCase] {
        for (width, shared, expect_xor) in [(1, true, true), (2, true, false), (1, false, false)] {
            let mut instructions = vec![
                SIRInstruction::Load(lhs, address(0), SIROffset::Static(0), width),
                SIRInstruction::Load(rhs, address(1), SIROffset::Static(0), width),
                SIRInstruction::Binary(cmp, lhs, op, rhs),
            ];
            for i in 2..if shared { 4 } else { 3 } {
                instructions.push(SIRInstruction::Store(
                    address(i),
                    SIROffset::Static(0),
                    1,
                    cmp,
                    vec![],
                    vec![],
                ));
            }
            let id = SirBlockId(0);
            let unit = ExecutionUnit {
                entry_block_id: id,
                blocks: [(
                    id,
                    BasicBlock {
                        id,
                        params: vec![],
                        instructions,
                        terminator: SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map: [(lhs, width), (rhs, width), (cmp, 1)]
                    .into_iter()
                    .map(|(reg, width)| {
                        (
                            reg,
                            RegisterType::Bit {
                                width,
                                signed: false,
                            },
                        )
                    })
                    .collect(),
            };
            unit.verify();
            let mut layout = empty_layout();
            layout.offsets = addresses.into_iter().zip(0..4).collect();
            layout.widths = addresses.into_iter().zip([width, width, 1, 1]).collect();
            layout.total_size = 4;
            layout.merged_total_size = 4;
            let function = lower_execution_unit(&unit, &layout, false);
            let has_xor = function
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| matches!(i, MInst::Xor { .. }));
            assert_eq!(
                has_xor, expect_xor,
                "{op:?}, width={width}, shared={shared}"
            );
        }
    }
}

#[test]
fn guarded_signed_comparisons_preserve_operand_widths() {
    for width in [2, 8, 32, 63, 64] {
        for op in [BinaryOp::LtS, BinaryOp::LeS, BinaryOp::GtS, BinaryOp::GeS] {
            for comparison_first in [true, false] {
                let addresses: Vec<_> = (0..4)
                    .map(|id| AbsoluteAddr {
                        instance_id: InstanceId(0),
                        var_id: VarId(id),
                    })
                    .collect();
                let address = |id: usize| {
                    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addresses[id])
                };
                let [lhs, rhs, guard, cmp, cond, yes, no, result] =
                    std::array::from_fn::<_, 8, _>(RegisterId);
                let (first, second) = if comparison_first {
                    (cmp, guard)
                } else {
                    (guard, cmp)
                };
                let unit = ExecutionUnit {
                    entry_block_id: SirBlockId(0),
                    register_map: [
                        (lhs, width),
                        (rhs, width),
                        (guard, 1),
                        (cmp, 1),
                        (cond, 1),
                        (yes, 8),
                        (no, 8),
                        (result, 8),
                    ]
                    .into_iter()
                    .map(|(reg, width)| {
                        (
                            reg,
                            RegisterType::Bit {
                                width,
                                signed: false,
                            },
                        )
                    })
                    .collect(),
                    blocks: [(
                        SirBlockId(0),
                        BasicBlock {
                            id: SirBlockId(0),
                            params: vec![],
                            instructions: vec![
                                SIRInstruction::Load(lhs, address(0), SIROffset::Static(0), width),
                                SIRInstruction::Load(rhs, address(1), SIROffset::Static(0), width),
                                SIRInstruction::Load(guard, address(2), SIROffset::Static(0), 1),
                                SIRInstruction::Binary(cmp, lhs, op, rhs),
                                SIRInstruction::Binary(cond, first, BinaryOp::LogicAnd, second),
                                SIRInstruction::Imm(yes, SIRValue::new(0xa5u8)),
                                SIRInstruction::Imm(no, SIRValue::new(0x5au8)),
                                SIRInstruction::Mux(result, cond, yes, no),
                                SIRInstruction::Store(
                                    address(3),
                                    SIROffset::Static(0),
                                    8,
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
                };
                unit.verify();
                let mut layout = empty_layout();
                layout.offsets = addresses.iter().copied().zip([0, 8, 16, 17]).collect();
                layout.widths = addresses
                    .iter()
                    .copied()
                    .zip([width, width, 1, 8])
                    .collect();
                layout.is_4states = addresses
                    .iter()
                    .copied()
                    .map(|addr| (addr, false))
                    .collect();
                layout.total_size = 24;
                layout.merged_total_size = 24;
                layout.working_base_offset = 24;
                layout.sparse_base_offset = 24;
                layout.triggered_bits_offset = 24;
                layout.scratch_base_offset = 24;
                let mut function = lower_execution_unit(&unit, &layout, false);
                assert!(
                    function
                        .blocks
                        .iter()
                        .flat_map(|block| &block.insts)
                        .any(|inst| matches!(inst, MInst::GuardedCmpSelect { .. }))
                );
                mir_legalize::legalize(&mut function);
                mir_opt::optimize(&mut function);
                let allocation = regalloc::run_regalloc(&mut function).unwrap();
                let emitted = emit::emit(
                    &function,
                    &allocation.assignment,
                    allocation.spill_frame_size,
                )
                .unwrap();
                let jit = JitCode::new(&emitted.code).unwrap();
                let mask = mask_for_width(width);
                let sign = 1u64 << (width - 1);
                let signed = |value: u64| ((value << (64 - width)) as i64) >> (64 - width);
                for left in [0, 1, sign - 1, sign, mask] {
                    for right in [0, 1, sign - 1, sign, mask] {
                        let predicate = match op {
                            BinaryOp::LtS => signed(left) < signed(right),
                            BinaryOp::LeS => signed(left) <= signed(right),
                            BinaryOp::GtS => signed(left) > signed(right),
                            BinaryOp::GeS => signed(left) >= signed(right),
                            _ => unreachable!(),
                        };
                        for enabled in [false, true] {
                            let mut state = vec![0u8; 24];
                            state[..8].copy_from_slice(&left.to_le_bytes());
                            state[8..16].copy_from_slice(&right.to_le_bytes());
                            state[16] = u8::from(enabled);
                            assert_eq!(unsafe { jit.call(&mut state) }, 0);
                            assert_eq!(
                                state[17],
                                if enabled && predicate { 0xa5 } else { 0x5a },
                                "width={width}, op={op:?}, comparison_first={comparison_first}, lhs={left:#x}, rhs={right:#x}, guard={enabled}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn single_use_counts_include_branches_and_saturate() {
    let mut unit = dense_branch_table_fixture();
    // The selector already has four uses. A further 253 in the same
    // instruction would wrap a byte counter back to a single use.
    let selector = RegisterId(0);
    let concat = RegisterId(300);
    unit.register_map
        .insert(concat, RegisterType::Logic { width: 506 });
    let entry = unit.blocks.get_mut(&unit.entry_block_id).unwrap();
    entry
        .instructions
        .push(SIRInstruction::Concat(concat, vec![selector; 253]));

    let blocks = ordered_sir_blocks(&unit);
    let sites = collect_sir_use_sites(&unit);
    let counts = SingleUseRegisters::collect(&unit, &blocks, concat.0 + 1, None);
    let from_sites = SingleUseRegisters::collect(&unit, &[], concat.0 + 1, Some(&sites));
    assert!(!counts.contains(&selector));
    assert!(!counts.contains(&concat));
    assert!(counts.contains(&RegisterId(4))); // branch condition
    for reg in unit.register_map.keys() {
        let single = sites.get(reg).is_some_and(|uses| uses.len() == 1);
        assert_eq!(counts.contains(reg), single, "{reg:?}");
        assert_eq!(from_sites.contains(reg), single, "{reg:?}");
    }
}

#[test]
fn recognizes_full_domain_selector_branch_spine() {
    let fixture = dense_branch_table_fixture();
    let constants = collect_exact_sir_constants(&fixture);
    let uses = collect_sir_use_sites(&fixture);
    let plans = find_selector_branch_table_plans(&fixture, &constants, &uses, false);

    let plan = &plans.roots[&SirBlockId(0)];
    assert_eq!(plan.selector, RegisterId(0));
    assert_eq!(plan.selector_width, 2);
    assert_eq!(
        plan.targets.as_ref(),
        &[SirBlockId(4), SirBlockId(5), SirBlockId(6), SirBlockId(7)]
    );
    assert_eq!(
        plans.removed_blocks,
        [SirBlockId(1), SirBlockId(2), SirBlockId(3)]
            .into_iter()
            .collect()
    );
    assert_eq!(plan.skip_indices, [0, 1, 2, 3].into_iter().collect());
}

#[test]
fn recognizes_partial_selector_branch_spine_with_original_default() {
    let mut fixture = dense_branch_table_fixture();
    let bit3 = RegisterType::Bit {
        width: 3,
        signed: false,
    };
    fixture.register_map.insert(RegisterId(0), bit3.clone());
    for key_register in [1, 5, 9, 13].map(RegisterId) {
        fixture.register_map.insert(key_register, bit3.clone());
    }
    let constants = collect_exact_sir_constants(&fixture);
    let uses = collect_sir_use_sites(&fixture);
    let plans = find_selector_branch_table_plans(&fixture, &constants, &uses, false);

    let plan = &plans.roots[&SirBlockId(0)];
    assert_eq!(plan.selector_width, 3);
    assert_eq!(
        plan.targets.as_ref(),
        &[
            SirBlockId(4),
            SirBlockId(5),
            SirBlockId(6),
            SirBlockId(7),
            SirBlockId(7),
            SirBlockId(7),
            SirBlockId(7),
            SirBlockId(7),
        ]
    );
    assert_eq!(
        plans.removed_blocks,
        [SirBlockId(1), SirBlockId(2), SirBlockId(3)]
            .into_iter()
            .collect()
    );
}

#[test]
fn lowers_a_single_target_switch_to_an_unconditional_jump() {
    let selector = RegisterId(0);
    let blocks = [
        (
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![SIRInstruction::Imm(selector, SIRValue::new(0_u8))],
                terminator: SIRTerminator::Switch {
                    selector,
                    cases: vec![
                        crate::SIRSwitchCase {
                            value: BigUint::from(1_u8),
                            target: SirBlockId(1),
                        },
                        crate::SIRSwitchCase {
                            value: BigUint::from(7_u8),
                            target: SirBlockId(1),
                        },
                    ],
                    default: SirBlockId(1),
                },
            },
        ),
        (
            SirBlockId(1),
            BasicBlock {
                id: SirBlockId(1),
                params: vec![],
                instructions: vec![],
                terminator: SIRTerminator::Return,
            },
        ),
    ]
    .into_iter()
    .collect();
    let eu = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks,
        register_map: [(
            selector,
            RegisterType::Bit {
                width: 7,
                signed: false,
            },
        )]
        .into_iter()
        .collect(),
    };

    let function = lower_execution_unit(&eu, &empty_layout(), false);
    assert!(matches!(
        function.blocks[0].insts.last(),
        Some(MInst::Jump { target: BlockId(1) })
    ));
    assert!(
        !function.blocks[0]
            .insts
            .iter()
            .any(|instruction| matches!(instruction, MInst::JumpTable { .. }))
    );
}

#[test]
fn recognizes_full_domain_dense_lookup_with_global_constants_and_zero_extended_conditions() {
    let fixture = dense_lookup_fixture(2);
    let plans = lookup_plans(&fixture);
    assert_eq!(plans.roots.len(), 2);

    let first = &plans.roots[&fixture.roots[0].1];
    assert_eq!(first.selector, fixture.selector);
    assert_eq!(first.selector_width, 2);
    assert_eq!(first.entries, vec![10, 11, 12, 13]);
    assert!(matches!(first.source, LookupSource::Cases(default) if default == fixture.defaults[0]));
    for &(_, compare_idx, concat_idx) in &fixture.conditions {
        assert!(plans.skip_indices.contains(&compare_idx));
        assert!(plans.skip_indices.contains(&concat_idx));
    }
    for indices in &fixture.mux_indices {
        assert!(indices.iter().all(|idx| plans.skip_indices.contains(idx)));
    }
}

#[test]
fn rejects_duplicate_missing_masked_and_mixed_selector_keys() {
    let mut duplicate = dense_lookup_fixture(1);
    let duplicate_key_idx = duplicate.key_defs[3].1;
    duplicate
        .eu
        .blocks
        .get_mut(&SirBlockId(0))
        .unwrap()
        .instructions[duplicate_key_idx] =
        SIRInstruction::Imm(duplicate.key_defs[3].0, SIRValue::new(2u8));
    assert!(lookup_plans(&duplicate).roots.is_empty());

    let mut missing = dense_lookup_fixture(1);
    let missing_key_idx = missing.key_defs[3].1;
    missing
        .eu
        .blocks
        .get_mut(&SirBlockId(0))
        .unwrap()
        .instructions[missing_key_idx] =
        SIRInstruction::Imm(missing.key_defs[3].0, SIRValue::new(4u8));
    assert!(lookup_plans(&missing).roots.is_empty());

    let mut masked = dense_lookup_fixture(1);
    let masked_key_idx = masked.key_defs[2].1;
    masked
        .eu
        .blocks
        .get_mut(&SirBlockId(0))
        .unwrap()
        .instructions[masked_key_idx] =
        SIRInstruction::Imm(masked.key_defs[2].0, SIRValue::new_four_state(2u8, 1u8));
    assert!(lookup_plans(&masked).roots.is_empty());

    let mut mixed = dense_lookup_fixture(1);
    let compare_idx = mixed.conditions[0].1;
    let key = mixed.key_defs[2].0;
    let compare_dst =
        sir_def_reg(&mixed.eu.blocks[&mixed.block_id].instructions[compare_idx]).unwrap();
    mixed
        .eu
        .blocks
        .get_mut(&mixed.block_id)
        .unwrap()
        .instructions[compare_idx] = SIRInstruction::Binary(
        compare_dst,
        mixed.alternate_selector,
        BinaryOp::EqWildcard,
        key,
    );
    assert!(lookup_plans(&mixed).roots.is_empty());
}

#[test]
fn group_dce_retains_shared_condition_when_unrecognized_code_uses_it() {
    let mut fixture = dense_lookup_fixture(2);
    let (condition, compare_idx, concat_idx) = fixture.conditions[0];
    let outside = RegisterId(
        fixture
            .eu
            .register_map
            .keys()
            .map(|reg| reg.0)
            .max()
            .unwrap()
            + 1,
    );
    fixture.eu.register_map.insert(
        outside,
        RegisterType::Bit {
            width: 2,
            signed: false,
        },
    );
    fixture
        .eu
        .blocks
        .get_mut(&fixture.block_id)
        .unwrap()
        .instructions
        .push(SIRInstruction::Unary(outside, UnaryOp::Ident, condition));

    let plans = lookup_plans(&fixture);
    assert_eq!(plans.roots.len(), 2);
    assert!(!plans.skip_indices.contains(&concat_idx));
    assert!(!plans.skip_indices.contains(&compare_idx));
}

#[test]
fn group_dce_retains_old_mux_and_its_inputs_for_an_outside_use() {
    let mut fixture = dense_lookup_fixture(1);
    let old_mux_idx = fixture.mux_indices[0][0];
    let old_mux = match fixture.eu.blocks[&fixture.block_id].instructions[old_mux_idx] {
        SIRInstruction::Mux(dst, ..) => dst,
        _ => unreachable!(),
    };
    let outside = RegisterId(
        fixture
            .eu
            .register_map
            .keys()
            .map(|reg| reg.0)
            .max()
            .unwrap()
            + 1,
    );
    fixture.eu.register_map.insert(
        outside,
        RegisterType::Bit {
            width: 8,
            signed: false,
        },
    );
    fixture
        .eu
        .blocks
        .get_mut(&fixture.block_id)
        .unwrap()
        .instructions
        .push(SIRInstruction::Unary(outside, UnaryOp::Ident, old_mux));

    let plans = lookup_plans(&fixture);
    assert_eq!(plans.roots.len(), 1);
    assert!(!plans.skip_indices.contains(&old_mux_idx));
    assert!(!plans.skip_indices.contains(&fixture.conditions[0].2));
}

#[test]
fn lowers_shared_selector_roots_to_cached_indexed_table_loads() {
    let mut fixture = dense_lookup_fixture(2);
    // Make the executable fixture verifier-valid; truncation of the
    // deliberately malformed payload is covered by the recognizer test.
    for inst in &mut fixture
        .eu
        .blocks
        .get_mut(&SirBlockId(0))
        .unwrap()
        .instructions
    {
        if let SIRInstruction::Imm(_, value) = inst
            && value.payload == BigUint::from(0x10du16)
        {
            value.payload = BigUint::from(13u8);
        }
    }

    let input_var = VarId::default();
    let mut first_output_var = input_var;
    first_output_var.0 += 1;
    let mut second_output_var = first_output_var;
    second_output_var.0 += 1;
    let input_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: input_var,
    };
    let first_output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: first_output_var,
    };
    let second_output_abs = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: second_output_var,
    };
    let input_addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, input_abs);
    let first_output_addr =
        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, first_output_abs);
    let second_output_addr =
        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, second_output_abs);

    let mut instructions = vec![SIRInstruction::Load(
        fixture.selector,
        input_addr,
        SIROffset::Static(0),
        2,
    )];
    instructions.extend(std::mem::take(
        &mut fixture
            .eu
            .blocks
            .get_mut(&SirBlockId(0))
            .unwrap()
            .instructions,
    ));
    instructions.extend(std::mem::take(
        &mut fixture
            .eu
            .blocks
            .get_mut(&fixture.block_id)
            .unwrap()
            .instructions,
    ));
    instructions.push(SIRInstruction::Store(
        first_output_addr,
        SIROffset::Static(0),
        8,
        fixture.roots[0].0,
        vec![],
        vec![],
    ));
    instructions.push(SIRInstruction::Store(
        second_output_addr,
        SIROffset::Static(0),
        8,
        fixture.roots[1].0,
        vec![],
        vec![],
    ));
    fixture.eu.blocks = [(
        SirBlockId(0),
        BasicBlock {
            id: SirBlockId(0),
            params: vec![],
            instructions,
            terminator: SIRTerminator::Return,
        },
    )]
    .into_iter()
    .collect();
    fixture.eu.entry_block_id = SirBlockId(0);
    fixture.eu.verify();

    let layout = MemoryLayout {
        trace: None,
        settle: None,
        four_state: false,
        mode: MemoryLayoutMode::Packed,
        unpacked_arrays: HashMap::default(),
        offsets: [
            (input_abs, 0),
            (first_output_abs, 8),
            (second_output_abs, 16),
        ]
        .into_iter()
        .collect(),
        widths: [
            (input_abs, 2),
            (first_output_abs, 8),
            (second_output_abs, 8),
        ]
        .into_iter()
        .collect(),
        is_4states: [
            (input_abs, false),
            (first_output_abs, false),
            (second_output_abs, false),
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

    let mut function = lower_execution_unit(&fixture.eu, &layout, false);
    function.verify();
    assert_eq!(function.constant_tables().len(), 2);
    assert!(
        function
            .constant_tables()
            .iter()
            .any(|table| table == &[10, 11, 12, 13])
    );
    assert!(
        function
            .constant_tables()
            .iter()
            .any(|table| table == &[26, 27, 28, 29])
    );
    let insts = function.blocks.iter().flat_map(|block| &block.insts);
    let (mut masks, mut scales, mut addresses, mut loads, mut comparisons) = (0, 0, 0, 0, 0);
    for inst in insts {
        match inst {
            MInst::AndImm { imm: 3, .. } => masks += 1,
            MInst::ShlImm { imm: 3, .. } => scales += 1,
            MInst::LoadConstantTableAddr { .. } => addresses += 1,
            MInst::LoadPtrIndexed {
                size: OpSize::S64, ..
            } => loads += 1,
            MInst::Cmp { .. } | MInst::CmpImm { .. } | MInst::Select { .. } => comparisons += 1,
            _ => {}
        }
    }
    assert_eq!(
        (masks, scales, addresses, loads, comparisons),
        (1, 1, 2, 2, 0)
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
    for selector in 0u8..4 {
        let mut state = vec![0u8; 24];
        state[0] = selector;
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state[8], 10 + selector);
        assert_eq!(state[16], 26 + selector);
    }
}

struct LookupFixture {
    eu: ExecutionUnit<RegionedAbsoluteAddr>,
    block_id: SirBlockId,
    roots: Vec<(RegisterId, usize)>,
    selector: RegisterId,
    alternate_selector: RegisterId,
    defaults: Vec<RegisterId>,
    key_defs: Vec<(RegisterId, usize)>,
    conditions: Vec<(RegisterId, usize, usize)>,
    mux_indices: Vec<Vec<usize>>,
}

struct LookupFixtureBuilder {
    next_reg: usize,
    register_map: HashMap<RegisterId, RegisterType>,
    constants: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
}

impl LookupFixtureBuilder {
    fn new() -> Self {
        Self {
            next_reg: 0,
            register_map: HashMap::default(),
            constants: Vec::new(),
            instructions: Vec::new(),
        }
    }

    fn register(&mut self, width: usize) -> RegisterId {
        let reg = RegisterId(self.next_reg);
        self.next_reg += 1;
        self.register_map.insert(
            reg,
            RegisterType::Bit {
                width,
                signed: false,
            },
        );
        reg
    }

    fn constant(&mut self, width: usize, value: u64, mask: u64) -> (RegisterId, usize) {
        let reg = self.register(width);
        let idx = self.constants.len();
        self.constants.push(SIRInstruction::Imm(
            reg,
            SIRValue::new_four_state(value, mask),
        ));
        (reg, idx)
    }

    fn instruction(
        &mut self,
        width: usize,
        make: impl FnOnce(RegisterId) -> SIRInstruction<RegionedAbsoluteAddr>,
    ) -> (RegisterId, usize) {
        let reg = self.register(width);
        let idx = self.instructions.len();
        self.instructions.push(make(reg));
        (reg, idx)
    }
}

fn dense_lookup_fixture(root_count: usize) -> LookupFixture {
    let mut builder = LookupFixtureBuilder::new();
    let selector = builder.register(2);
    let alternate_selector = builder.register(2);
    let (zero, _) = builder.constant(1, 0, 0);
    let mut key_defs = Vec::new();
    for key in 0..4 {
        key_defs.push(builder.constant(2, key, 0));
    }
    let mut defaults = Vec::new();
    let mut value_regs = Vec::new();
    for root in 0..root_count {
        defaults.push(builder.constant(8, 0xe0 + root as u64, 0).0);
        let mut values = Vec::new();
        for key in 0..4 {
            // Key 3 deliberately carries a payload bit outside the
            // logical result width.  Table construction must truncate it
            // exactly like ordinary SIR immediate lowering.
            let value = if root == 0 && key == 3 {
                0x100 + 13
            } else {
                10 + root as u64 * 16 + key as u64
            };
            values.push(builder.constant(8, value, 0).0);
        }
        value_regs.push(values);
    }

    // Use a non-sorted stage order so the test observes that key/value
    // association, rather than mux position, defines the table entry.
    let stage_keys = [2usize, 0, 3, 1];
    let mut conditions = Vec::new();
    for (stage, &key) in stage_keys.iter().enumerate() {
        let key_reg = key_defs[key].0;
        let (compare, compare_idx) = if stage % 2 == 0 {
            builder.instruction(1, |dst| {
                SIRInstruction::Binary(dst, selector, BinaryOp::EqWildcard, key_reg)
            })
        } else {
            // Exact equality is symmetric; exercise a constant LHS too.
            builder.instruction(1, |dst| {
                SIRInstruction::Binary(dst, key_reg, BinaryOp::Eq, selector)
            })
        };
        let (condition, concat_idx) =
            builder.instruction(2, |dst| SIRInstruction::Concat(dst, vec![zero, compare]));
        conditions.push((condition, compare_idx, concat_idx));
    }

    let mut roots = Vec::new();
    let mut mux_indices = Vec::new();
    for root in 0..root_count {
        let mut previous = defaults[root];
        let mut indices = Vec::new();
        for (stage, &key) in stage_keys.iter().enumerate() {
            let condition = conditions[stage].0;
            let then_value = value_regs[root][key];
            let (next, idx) = builder.instruction(8, |dst| {
                SIRInstruction::Mux(dst, condition, then_value, previous)
            });
            previous = next;
            indices.push(idx);
        }
        roots.push((previous, *indices.last().unwrap()));
        mux_indices.push(indices);
    }

    let constants_block = BasicBlock {
        id: SirBlockId(0),
        params: vec![],
        instructions: builder.constants,
        terminator: SIRTerminator::Jump(SirBlockId(1), vec![]),
    };
    let lookup_block = BasicBlock {
        id: SirBlockId(1),
        params: vec![],
        instructions: builder.instructions,
        terminator: SIRTerminator::Return,
    };
    LookupFixture {
        eu: ExecutionUnit {
            entry_block_id: SirBlockId(0),
            blocks: [
                (SirBlockId(0), constants_block),
                (SirBlockId(1), lookup_block),
            ]
            .into_iter()
            .collect(),
            register_map: builder.register_map,
        },
        block_id: SirBlockId(1),
        roots,
        selector,
        alternate_selector,
        defaults,
        key_defs,
        conditions,
        mux_indices,
    }
}

fn lookup_plans(fixture: &LookupFixture) -> DenseLookupPlans {
    let constants = collect_exact_sir_constants(&fixture.eu);
    let uses = collect_sir_use_sites(&fixture.eu);
    find_dense_lookup_plans(
        &fixture.eu.blocks[&fixture.block_id],
        &fixture.eu.register_map,
        &constants,
        &uses,
        &HashMap::default(),
        None,
    )
}

fn dense_branch_table_fixture() -> ExecutionUnit<RegionedAbsoluteAddr> {
    let selector = RegisterId(0);
    let bit_type = |width| RegisterType::Bit {
        width,
        signed: false,
    };
    let mut register_map = [(selector, bit_type(2))]
        .into_iter()
        .collect::<HashMap<_, _>>();
    let mut blocks = HashMap::default();
    let mut next_register = 1usize;

    for key in 0..4usize {
        let key_register = RegisterId(next_register);
        let comparison = RegisterId(next_register + 1);
        let reduced = RegisterId(next_register + 2);
        let condition = RegisterId(next_register + 3);
        next_register += 4;
        register_map.insert(key_register, bit_type(2));
        register_map.insert(comparison, bit_type(1));
        register_map.insert(reduced, bit_type(1));
        register_map.insert(condition, bit_type(1));
        let false_target = if key + 1 < 4 {
            SirBlockId(key + 1)
        } else {
            SirBlockId(7)
        };
        blocks.insert(
            SirBlockId(key),
            BasicBlock {
                id: SirBlockId(key),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Imm(key_register, SIRValue::new(BigUint::from(key as u64))),
                    SIRInstruction::Binary(
                        comparison,
                        selector,
                        BinaryOp::EqWildcard,
                        key_register,
                    ),
                    SIRInstruction::Unary(reduced, UnaryOp::Or, comparison),
                    SIRInstruction::Unary(condition, UnaryOp::ToTwoState, reduced),
                ],
                terminator: SIRTerminator::Branch {
                    cond: condition,
                    true_block: (SirBlockId(4 + key), vec![]),
                    false_block: (false_target, vec![]),
                },
            },
        );
    }
    for block in 4..8 {
        blocks.insert(
            SirBlockId(block),
            BasicBlock {
                id: SirBlockId(block),
                params: vec![],
                instructions: vec![],
                terminator: SIRTerminator::Return,
            },
        );
    }
    ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks,
        register_map,
    }
}

#[test]
fn rejects_width_default_and_direction_mismatches() {
    let mut default_width = dense_lookup_fixture(1);
    default_width.eu.register_map.insert(
        default_width.defaults[0],
        RegisterType::Bit {
            width: 7,
            signed: false,
        },
    );
    assert!(lookup_plans(&default_width).roots.is_empty());

    let mut wide_selector = dense_lookup_fixture(1);
    wide_selector.eu.register_map.insert(
        wide_selector.selector,
        RegisterType::Bit {
            width: usize::BITS as usize,
            signed: false,
        },
    );
    for &(key, _) in &wide_selector.key_defs {
        wide_selector.eu.register_map.insert(
            key,
            RegisterType::Bit {
                width: usize::BITS as usize,
                signed: false,
            },
        );
    }
    assert!(lookup_plans(&wide_selector).roots.is_empty());

    let mut reversed_wildcard = dense_lookup_fixture(1);
    let compare_idx = reversed_wildcard.conditions[0].1;
    let compare = &mut reversed_wildcard
        .eu
        .blocks
        .get_mut(&reversed_wildcard.block_id)
        .unwrap()
        .instructions[compare_idx];
    let (dst, selector, key) = match compare {
        SIRInstruction::Binary(dst, selector, BinaryOp::EqWildcard, key) => (*dst, *selector, *key),
        _ => unreachable!(),
    };
    *compare = SIRInstruction::Binary(dst, key, BinaryOp::EqWildcard, selector);
    assert!(lookup_plans(&reversed_wildcard).roots.is_empty());

    let mut wide_result = dense_lookup_fixture(1);
    wide_result.eu.register_map.insert(
        wide_result.roots[0].0,
        RegisterType::Bit {
            width: 65,
            signed: false,
        },
    );
    assert!(lookup_plans(&wide_result).roots.is_empty());
}

#[test]
fn extern_results_use_encodable_masks_at_every_width() {
    for width in [1, 8, 31, 32, 33, 35, 40, 63, 64] {
        for four_state in [false, true] {
            let result = RegisterId(0);
            let input = RegisterId(1);
            let unit = ExecutionUnit {
                entry_block_id: SirBlockId(0),
                register_map: HashMap::from_iter([
                    (
                        result,
                        RegisterType::Bit {
                            width,
                            signed: false,
                        },
                    ),
                    (
                        input,
                        RegisterType::Bit {
                            width: 64,
                            signed: false,
                        },
                    ),
                ]),
                blocks: HashMap::from_iter([(
                    SirBlockId(0),
                    BasicBlock {
                        id: SirBlockId(0),
                        params: vec![],
                        instructions: vec![
                            SIRInstruction::Imm(input, SIRValue::new(1.5f64.to_bits())),
                            SIRInstruction::Unary(
                                result,
                                UnaryOp::Float {
                                    op: celox_sir::FloatUnaryOp::ToUnsigned { width, round: true },
                                    precision: celox_sir::FloatPrecision::F64,
                                },
                                input,
                            ),
                        ],
                        terminator: SIRTerminator::Return,
                    },
                )]),
            };
            let function = lower_execution_unit(&unit, &empty_layout(), four_state);
            super::super::super::mir_verify::verify_function(&function)
                .unwrap_or_else(|error| panic!("width={width} four_state={four_state}: {error}"));
        }
    }
}

/// A select of a loaded two-state bit between a power of two and zero is the
/// bit shifted into place; one between a value and zero is the value under
/// a mask of the bit. Both replace a test and a conditional move.
#[test]
fn loaded_bit_selects_lower_to_shifts_and_masks() {
    let addresses: Vec<_> = (0..5)
        .map(|id| AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: VarId(id),
        })
        .collect();
    let address =
        |id: usize| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addresses[id]);
    let [cond, value, bit, zero, shifted, cleared, kept] =
        std::array::from_fn::<_, 7, _>(RegisterId);
    let store = |register, id| {
        SIRInstruction::Store(
            address(id),
            SIROffset::Static(0),
            8,
            register,
            vec![],
            vec![],
        )
    };
    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        register_map: [
            (cond, 1),
            (value, 8),
            (bit, 8),
            (zero, 8),
            (shifted, 8),
            (cleared, 8),
            (kept, 8),
        ]
        .into_iter()
        .map(|(reg, width)| {
            (
                reg,
                RegisterType::Bit {
                    width,
                    signed: false,
                },
            )
        })
        .collect(),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Load(cond, address(0), SIROffset::Static(0), 1),
                    SIRInstruction::Load(value, address(1), SIROffset::Static(0), 8),
                    SIRInstruction::Imm(bit, SIRValue::new(0x10u8)),
                    SIRInstruction::Imm(zero, SIRValue::new(0u8)),
                    SIRInstruction::Mux(shifted, cond, bit, zero),
                    SIRInstruction::Mux(cleared, cond, zero, value),
                    SIRInstruction::Mux(kept, cond, value, zero),
                    store(shifted, 2),
                    store(cleared, 3),
                    store(kept, 4),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
    };
    unit.verify();
    let mut layout = empty_layout();
    layout.offsets = addresses.iter().copied().zip([0, 1, 2, 3, 4]).collect();
    layout.widths = addresses.iter().copied().zip([1, 8, 8, 8, 8]).collect();
    layout.is_4states = addresses
        .iter()
        .copied()
        .map(|addr| (addr, false))
        .collect();
    layout.total_size = 8;
    layout.merged_total_size = 8;
    layout.working_base_offset = 8;
    layout.sparse_base_offset = 8;
    layout.triggered_bits_offset = 8;
    layout.scratch_base_offset = 8;
    let mut function = lower_execution_unit(&unit, &layout, false);
    let insts: Vec<_> = function
        .blocks
        .iter()
        .flat_map(|block| &block.insts)
        .collect();
    assert!(
        !insts
            .iter()
            .any(|inst| matches!(inst, MInst::Select { .. }))
    );
    assert!(
        insts
            .iter()
            .any(|inst| matches!(inst, MInst::ShlImm { imm: 4, .. }))
    );
    assert!(insts.iter().any(|inst| matches!(inst, MInst::Neg { .. })));
    assert!(
        insts
            .iter()
            .any(|inst| matches!(inst, MInst::SubImm { imm: 1, .. }))
    );
    mir_legalize::legalize(&mut function);
    mir_opt::optimize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    for set in [false, true] {
        for input in [0u8, 0x5a, 0xff] {
            let mut state = vec![0u8; 8];
            state[0] = u8::from(set);
            state[1] = input;
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            assert_eq!(state[2], if set { 0x10 } else { 0 }, "set={set}");
            assert_eq!(
                state[3],
                if set { 0 } else { input },
                "set={set}, input={input:#x}"
            );
            assert_eq!(
                state[4],
                if set { input } else { 0 },
                "set={set}, input={input:#x}"
            );
        }
    }
}

#[test]
fn packed_constant_load_returns_only_the_requested_bits_at_every_byte() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let mut b = celox_sir::SIRBuilder::new();
    let index = b.alloc_bit(8, false);
    let zero = b.alloc_bit(3, false);
    let offset = b.alloc_bit(11, false);
    let table = b.alloc_bit(2048, false);
    let shifted = b.alloc_bit(2048, false);
    let result = b.alloc_bit(5, false);
    let bytes: Vec<_> = (0..=255u8).map(|i| i.wrapping_mul(97)).collect();
    b.emit(SIRInstruction::Load(
        index,
        region(0),
        SIROffset::Static(0),
        8,
    ));
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.emit(SIRInstruction::Concat(offset, vec![index, zero]));
    b.emit(SIRInstruction::Imm(
        table,
        SIRValue::new(BigUint::from_bytes_le(&bytes)),
    ));
    b.emit(SIRInstruction::Binary(
        shifted,
        table,
        BinaryOp::Shr,
        offset,
    ));
    b.emit(SIRInstruction::Slice(result, shifted, 0, 5));
    b.emit(SIRInstruction::Store(
        region(1),
        SIROffset::Static(0),
        5,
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
    let mut layout = empty_layout();
    layout.offsets = [(address(0), 0), (address(1), 8)].into_iter().collect();
    layout.widths = [(address(0), 8), (address(1), 5)].into_iter().collect();
    layout.is_4states = [(address(0), false), (address(1), false)]
        .into_iter()
        .collect();
    layout.total_size = 16;
    layout.merged_total_size = 16;
    let mut f = lower_execution_unit(&unit, &layout, false);
    assert!(f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(
        i,
        MInst::LoadPtrIndexed {
            size: OpSize::S8,
            ..
        }
    )));
    mir_legalize::legalize(&mut f);
    mir_opt::optimize(&mut f);
    let allocation = regalloc::run_regalloc(&mut f).unwrap();
    let emitted = emit::emit(&f, &allocation.assignment, allocation.spill_frame_size).unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    for (index, expected) in bytes.into_iter().enumerate() {
        let mut state = vec![0u8; 16];
        state[0] = index as u8;
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state[8], expected & 31);
    }
}

#[test]
fn lowers_four_state_full_domain_branch_table_with_unknown_mask_guard() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let selector = RegisterId(0);
    let mut register_map = HashMap::from_iter([(selector, RegisterType::Logic { width: 2 })]);
    let mut blocks = HashMap::default();
    let mut next_register = 1usize;

    for key in 0..4usize {
        let key_reg = RegisterId(next_register);
        let cmp = RegisterId(next_register + 1);
        let red = RegisterId(next_register + 2);
        let cond = RegisterId(next_register + 3);
        next_register += 4;
        register_map.insert(key_reg, RegisterType::Logic { width: 2 });
        register_map.insert(cmp, RegisterType::Logic { width: 1 });
        register_map.insert(red, RegisterType::Logic { width: 1 });
        register_map.insert(
            cond,
            RegisterType::Bit {
                width: 1,
                signed: false,
            },
        );
        let mut instructions = Vec::new();
        if key == 0 {
            instructions.push(SIRInstruction::Load(
                selector,
                region(0),
                SIROffset::Static(0),
                2,
            ));
        }
        instructions.extend([
            SIRInstruction::Imm(key_reg, SIRValue::new(BigUint::from(key as u64))),
            SIRInstruction::Binary(cmp, selector, BinaryOp::EqWildcard, key_reg),
            SIRInstruction::Unary(red, UnaryOp::Or, cmp),
            SIRInstruction::Unary(cond, UnaryOp::ToTwoState, red),
        ]);
        let false_target = if key + 1 < 4 {
            SirBlockId(key + 1)
        } else {
            SirBlockId(8)
        };
        blocks.insert(
            SirBlockId(key),
            BasicBlock {
                id: SirBlockId(key),
                params: vec![],
                instructions,
                terminator: SIRTerminator::Branch {
                    cond,
                    true_block: (SirBlockId(4 + key), vec![]),
                    false_block: (false_target, vec![]),
                },
            },
        );
    }

    for key in 0..4usize {
        let out_reg = RegisterId(next_register);
        next_register += 1;
        register_map.insert(out_reg, RegisterType::Logic { width: 8 });
        blocks.insert(
            SirBlockId(4 + key),
            BasicBlock {
                id: SirBlockId(4 + key),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Imm(out_reg, SIRValue::new(0x10u8 + key as u8)),
                    SIRInstruction::Store(
                        region(1),
                        SIROffset::Static(0),
                        8,
                        out_reg,
                        vec![],
                        vec![],
                    ),
                ],
                terminator: SIRTerminator::Return,
            },
        );
    }
    let default_reg = RegisterId(next_register);
    register_map.insert(default_reg, RegisterType::Logic { width: 8 });
    blocks.insert(
        SirBlockId(8),
        BasicBlock {
            id: SirBlockId(8),
            params: vec![],
            instructions: vec![
                SIRInstruction::Imm(default_reg, SIRValue::new(0xeeu8)),
                SIRInstruction::Store(
                    region(1),
                    SIROffset::Static(0),
                    8,
                    default_reg,
                    vec![],
                    vec![],
                ),
            ],
            terminator: SIRTerminator::Return,
        },
    );

    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks,
        register_map,
    };
    unit.verify();

    let constants = collect_exact_sir_constants(&unit);
    let uses = collect_sir_use_sites(&unit);
    let plans = find_selector_branch_table_plans(&unit, &constants, &uses, true);
    let plan = &plans.roots[&SirBlockId(0)];
    assert_eq!(plan.default, SirBlockId(8));
    assert_eq!(
        plan.targets.as_ref(),
        &[SirBlockId(4), SirBlockId(5), SirBlockId(6), SirBlockId(7)]
    );

    let mut layout = empty_layout();
    layout.four_state = true;
    layout.offsets = [(address(0), 0), (address(1), 8)].into_iter().collect();
    layout.widths = [(address(0), 2), (address(1), 8)].into_iter().collect();
    layout.is_4states = [(address(0), true), (address(1), true)]
        .into_iter()
        .collect();
    layout.total_size = 16;
    layout.merged_total_size = 16;

    let mut function = lower_execution_unit(&unit, &layout, true);
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, MInst::JumpTable { .. })),
        "expected a 4-state selector jump table"
    );
    mir_legalize::legalize(&mut function);
    mir_opt::optimize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();

    for val in 0u8..4 {
        for mask in 0u8..4 {
            let mut state = vec![0u8; 16];
            state[0] = val;
            state[1] = mask;
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let expected = if mask == 0 { 0x10 + val } else { 0xee };
            assert_eq!(
                (state[8], state[9]),
                (expected, 0),
                "selector val={val:#b} mask={mask:#b}"
            );
        }
    }
}

#[test]
fn lowers_four_state_full_domain_branch_table_with_known_two_state_selector_and_prunes_unreachable_default()
 {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));
    let selector = RegisterId(0);
    let join_param = RegisterId(99);
    let mut register_map = HashMap::from_iter([
        (
            selector,
            RegisterType::Bit {
                width: 2,
                signed: false,
            },
        ),
        (join_param, RegisterType::Logic { width: 8 }),
    ]);
    let mut blocks = HashMap::default();
    let mut next_register = 1usize;

    for key in 0..4usize {
        let key_reg = RegisterId(next_register);
        let cmp = RegisterId(next_register + 1);
        let red = RegisterId(next_register + 2);
        let cond = RegisterId(next_register + 3);
        next_register += 4;
        register_map.insert(key_reg, RegisterType::Logic { width: 2 });
        register_map.insert(cmp, RegisterType::Logic { width: 1 });
        register_map.insert(red, RegisterType::Logic { width: 1 });
        register_map.insert(
            cond,
            RegisterType::Bit {
                width: 1,
                signed: false,
            },
        );
        let mut instructions = Vec::new();
        if key == 0 {
            instructions.push(SIRInstruction::Load(
                selector,
                region(0),
                SIROffset::Static(0),
                2,
            ));
        }
        instructions.extend([
            SIRInstruction::Imm(key_reg, SIRValue::new(BigUint::from(key as u64))),
            SIRInstruction::Binary(cmp, selector, BinaryOp::EqWildcard, key_reg),
            SIRInstruction::Unary(red, UnaryOp::Or, cmp),
            SIRInstruction::Unary(cond, UnaryOp::ToTwoState, red),
        ]);
        let false_target = if key + 1 < 4 {
            SirBlockId(key + 1)
        } else {
            SirBlockId(8)
        };
        blocks.insert(
            SirBlockId(key),
            BasicBlock {
                id: SirBlockId(key),
                params: vec![],
                instructions,
                terminator: SIRTerminator::Branch {
                    cond,
                    true_block: (SirBlockId(4 + key), vec![]),
                    false_block: (false_target, vec![]),
                },
            },
        );
    }

    for key in 0..4usize {
        let out_reg = RegisterId(next_register);
        next_register += 1;
        register_map.insert(out_reg, RegisterType::Logic { width: 8 });
        blocks.insert(
            SirBlockId(4 + key),
            BasicBlock {
                id: SirBlockId(4 + key),
                params: vec![],
                instructions: vec![SIRInstruction::Imm(
                    out_reg,
                    SIRValue::new(0x20u8 + key as u8),
                )],
                terminator: SIRTerminator::Jump(SirBlockId(9), vec![out_reg]),
            },
        );
    }
    let default_reg = RegisterId(next_register);
    register_map.insert(default_reg, RegisterType::Logic { width: 8 });
    blocks.insert(
        SirBlockId(8),
        BasicBlock {
            id: SirBlockId(8),
            params: vec![],
            instructions: vec![SIRInstruction::Imm(default_reg, SIRValue::new(0xeeu8))],
            terminator: SIRTerminator::Jump(SirBlockId(9), vec![default_reg]),
        },
    );
    blocks.insert(
        SirBlockId(9),
        BasicBlock {
            id: SirBlockId(9),
            params: vec![join_param],
            instructions: vec![SIRInstruction::Store(
                region(1),
                SIROffset::Static(0),
                8,
                join_param,
                vec![],
                vec![],
            )],
            terminator: SIRTerminator::Return,
        },
    );

    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks,
        register_map,
    };
    unit.verify();

    let mut layout = empty_layout();
    layout.four_state = true;
    layout.offsets = [(address(0), 0), (address(1), 8)].into_iter().collect();
    layout.widths = [(address(0), 2), (address(1), 8)].into_iter().collect();
    // Selector is specialized to 2-state inside a mixed 4-state unit.
    layout.is_4states = [(address(0), false), (address(1), true)]
        .into_iter()
        .collect();
    layout.total_size = 16;
    layout.merged_total_size = 16;

    let mut function = lower_execution_unit(&unit, &layout, true);
    function.verify();
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, MInst::JumpTable { .. })),
        "expected jump table for full-domain known-2-state selector"
    );
    mir_legalize::legalize(&mut function);
    function.verify();
    mir_opt::optimize(&mut function);
    function.verify();
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();

    for val in 0u8..4 {
        let mut state = vec![0u8; 16];
        state[0] = val;
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!((state[8], state[9]), (0x20 + val, 0));
    }
}

#[test]
fn four_state_scalar_idioms_match_ieee_truth_tables() {
    let address = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address(id));

    let mut b = celox_sir::SIRBuilder::new();
    let a = b.alloc_logic(1);
    let b_reg = b.alloc_logic(1);
    let wide = b.alloc_logic(4);

    b.emit(SIRInstruction::Load(a, region(0), SIROffset::Static(0), 1));
    b.emit(SIRInstruction::Load(
        b_reg,
        region(1),
        SIROffset::Static(0),
        1,
    ));
    b.emit(SIRInstruction::Load(
        wide,
        region(2),
        SIROffset::Static(0),
        4,
    ));

    // 1-bit LogicNot and ToTwoState(LogicNot(a))
    let lnot_a = b.alloc_logic(1);
    b.emit(SIRInstruction::Unary(lnot_a, UnaryOp::LogicNot, a));
    let lnot_a_2s = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Unary(
        lnot_a_2s,
        UnaryOp::ToTwoState,
        lnot_a,
    ));

    // ToTwoState(Or(wide))
    let red_or = b.alloc_logic(1);
    b.emit(SIRInstruction::Unary(red_or, UnaryOp::Or, wide));
    let red_or_2s = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Unary(
        red_or_2s,
        UnaryOp::ToTwoState,
        red_or,
    ));

    // EqCase(wide, ToTwoState(wide)) and NeCase(wide, ToTwoState(wide))
    let wide_2s = b.alloc_bit(4, false);
    b.emit(SIRInstruction::Unary(wide_2s, UnaryOp::ToTwoState, wide));
    let is_known = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Binary(
        is_known,
        wide,
        BinaryOp::EqCase,
        wide_2s,
    ));
    let is_unknown = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Binary(
        is_unknown,
        wide,
        BinaryOp::NeCase,
        wide_2s,
    ));

    // 1-bit And, Or, Xor
    let and_ab = b.alloc_logic(1);
    b.emit(SIRInstruction::Binary(and_ab, a, BinaryOp::And, b_reg));
    let or_ab = b.alloc_logic(1);
    b.emit(SIRInstruction::Binary(or_ab, a, BinaryOp::Or, b_reg));
    let xor_ab = b.alloc_logic(1);
    b.emit(SIRInstruction::Binary(xor_ab, a, BinaryOp::Xor, b_reg));

    for (slot, reg) in [
        (3, lnot_a),
        (4, lnot_a_2s),
        (5, red_or_2s),
        (6, is_known),
        (7, is_unknown),
        (8, and_ab),
        (9, or_ab),
        (10, xor_ab),
    ] {
        b.emit(SIRInstruction::Store(
            region(slot),
            SIROffset::Static(0),
            1,
            reg,
            vec![],
            vec![],
        ));
    }

    let entry_block_id = b.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = b.drain();
    let unit = ExecutionUnit {
        entry_block_id,
        blocks,
        register_map,
    };
    unit.verify();

    let mut layout = empty_layout();
    layout.four_state = true;
    let widths = [1usize, 1, 4, 1, 1, 1, 1, 1, 1, 1, 1];
    let is_4states = [
        true, true, true, true, false, false, false, false, true, true, true,
    ];
    for id in 0..11u32 {
        let addr = address(id);
        layout.offsets.insert(addr, id as usize * 2);
        layout.widths.insert(addr, widths[id as usize]);
        layout.is_4states.insert(addr, is_4states[id as usize]);
    }
    layout.total_size = 32;
    layout.merged_total_size = 32;

    let mut function = lower_execution_unit(&unit, &layout, true);
    mir_legalize::legalize(&mut function);
    mir_opt::optimize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();

    // Four-state 1-bit encoding: 0=(0,0), 1=(1,0), Z=(0,1), X=(1,1)
    let bits = [(0u8, 0u8), (1, 0), (0, 1), (1, 1)];
    for &(av, am) in &bits {
        for &(bv, bm) in &bits {
            for wv in [0u8, 0b0101, 0b1111] {
                for wm in [0u8, 0b0010, 0b0101, 0b1111] {
                    let mut state = vec![0u8; 32];
                    state[0] = av;
                    state[1] = am;
                    state[2] = bv;
                    state[3] = bm;
                    state[4] = wv;
                    state[5] = wm;
                    assert_eq!(unsafe { jit.call(&mut state) }, 0);

                    let exp_lnot = if am != 0 { (1, 1) } else { (1 ^ av, 0) };
                    assert_eq!((state[6], state[7]), exp_lnot, "lnot a=({av},{am})");

                    let exp_lnot_2s = u8::from(av == 0 && am == 0);
                    assert_eq!(state[8], exp_lnot_2s, "lnot_2s a=({av},{am})");

                    let known_ones = wv & !wm;
                    let exp_red_or_2s = u8::from(known_ones != 0);
                    assert_eq!(state[10], exp_red_or_2s, "red_or_2s w=({wv:#b},{wm:#b})");

                    assert_eq!(state[12], u8::from(wm == 0), "is_known w=({wv:#b},{wm:#b})");
                    assert_eq!(
                        state[14],
                        u8::from(wm != 0),
                        "is_unknown w=({wv:#b},{wm:#b})"
                    );

                    // IEEE 4-state 1-bit And/Or/Xor (Z normalizes to X when result is unknown)
                    let a_zero = av == 0 && am == 0;
                    let b_zero = bv == 0 && bm == 0;
                    let a_one = av == 1 && am == 0;
                    let b_one = bv == 1 && bm == 0;
                    let exp_and = if a_zero || b_zero {
                        (0, 0)
                    } else if a_one && b_one {
                        (1, 0)
                    } else {
                        (1, 1)
                    };
                    let exp_or = if a_one || b_one {
                        (1, 0)
                    } else if a_zero && b_zero {
                        (0, 0)
                    } else {
                        (1, 1)
                    };
                    let exp_xor = if am == 0 && bm == 0 {
                        (av ^ bv, 0)
                    } else {
                        (1, 1)
                    };
                    assert_eq!(
                        (state[16], state[17]),
                        exp_and,
                        "and a=({av},{am}) b=({bv},{bm})"
                    );
                    assert_eq!(
                        (state[18], state[19]),
                        exp_or,
                        "or a=({av},{am}) b=({bv},{bm})"
                    );
                    assert_eq!(
                        (state[20], state[21]),
                        exp_xor,
                        "xor a=({av},{am}) b=({bv},{bm})"
                    );
                }
            }
        }
    }
}
