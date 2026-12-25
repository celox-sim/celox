use super::*;

#[test]
fn empty_function_does_not_require_unused_host_isa_features() {
    let mut function = MFunction::new(VRegAllocator::new(), Vec::new());
    let mut block = MBlock::new(BlockId(0));
    block.push(MInst::Return);
    function.push_block(block);

    let emitted = emit(&function, &AssignmentMap::default(), 0).unwrap();

    assert_eq!(
        emitted.required_image_features
            & (IMAGE_FEATURE_BMI2 | IMAGE_FEATURE_AVX | IMAGE_FEATURE_POPCNT),
        0
    );
}

#[test]
fn spilled_pack_scratch_uses_baseline_move_without_avx_requirement() {
    let mut vregs = VRegAllocator::new();
    let low = vregs.alloc();
    let high = vregs.alloc();
    let mut function = MFunction::new(vregs, vec![SpillDesc::transient(); 2]);
    function.target_features = X86Features::for_test_with_avx(false, true);
    let scratch = function.alloc_x86_vec();
    let destination = function.alloc_x86_vec();
    let mut block = MBlock::new(BlockId(0));
    block.push(MInst::LoadImm { dst: low, value: 1 });
    block.push(MInst::LoadImm {
        dst: high,
        value: 2,
    });
    block.push(MInst::X86Simd(X86SimdInst::Scratch128 { dst: scratch }));
    block.push(MInst::X86Simd(X86SimdInst::Pack128 {
        dst: destination,
        low,
        high,
        scratch: Some(scratch),
    }));
    block.push(MInst::Return);
    function.push_block(block);
    function.verify();

    let mut assignment = AssignmentMap::default();
    assignment.set(low, PhysReg::RAX);
    assignment.set(high, PhysReg::RBX);
    assignment.set_x86_vector(scratch, X86VectorLocation::Stack(0));
    assignment.set_x86_vector(destination, X86VectorLocation::Register(X86PhysVec(0)));

    let emitted = emit(&function, &assignment, 16).unwrap();
    assert_eq!(emitted.required_image_features & IMAGE_FEATURE_AVX, 0);

    let mut decoder = Decoder::new(64, &emitted.code[..emitted.text_size], DecoderOptions::NONE);
    let mut instructions = Vec::new();
    while decoder.can_decode() {
        instructions.push(decoder.decode());
    }
    assert!(
        instructions
            .iter()
            .any(|instruction| instruction.mnemonic() == Mnemonic::Movdqu)
    );
    assert!(
        !instructions
            .iter()
            .any(|instruction| instruction.mnemonic() == Mnemonic::Vmovdqu)
    );
}

#[test]
fn popcnt_instruction_records_its_image_requirement() {
    let mut vregs = VRegAllocator::new();
    let src = vregs.alloc();
    let dst = vregs.alloc();
    let mut function = MFunction::new(vregs, vec![SpillDesc::transient(); 2]);
    function.target_features = X86Features::for_test(false);
    let mut block = MBlock::new(BlockId(0));
    block.push(MInst::LoadImm { dst: src, value: 7 });
    block.push(MInst::Popcnt { dst, src });
    block.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 0,
        src: dst,
        size: OpSize::S64,
    });
    block.push(MInst::Return);
    function.push_block(block);

    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();

    assert_ne!(emitted.required_image_features & IMAGE_FEATURE_POPCNT, 0);
}

#[test]
fn target_cpu_profiles_produce_expected_feature_bits() {
    use crate::NativeTargetCpu;
    use crate::native::features::{
        IMAGE_FEATURE_AVX, IMAGE_FEATURE_BMI1, IMAGE_FEATURE_BMI2, IMAGE_FEATURE_POPCNT,
        detected_image_feature_bits, target_image_feature_bits,
    };

    assert_eq!(target_image_feature_bits(NativeTargetCpu::Portable), 0);
    assert_eq!(
        target_image_feature_bits(NativeTargetCpu::X86_64V3),
        IMAGE_FEATURE_BMI1 | IMAGE_FEATURE_BMI2 | IMAGE_FEATURE_AVX | IMAGE_FEATURE_POPCNT
    );
    assert_eq!(
        target_image_feature_bits(NativeTargetCpu::Native),
        detected_image_feature_bits()
    );
}

#[test]
fn portable_target_cpu_emits_zero_required_features_for_variable_shift() {
    use crate::{
        AbsoluteAddr, BasicBlock, BinaryOp, BlockId as SirBlockId, ExecutionUnit, InstanceId,
        MemoryLayout, NativeTargetCpu, RegionedAbsoluteAddr, RegisterId, RegisterType,
        SIRInstruction, SIROffset, SIRTerminator, STABLE_REGION, X86BackendOptions,
    };
    use celox_design::StateObjectId as VarId;
    use celox_state_layout::MemoryLayoutMode;

    let addr = |id| AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: VarId(id),
    };
    let region = |id| RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addr(id));
    let [lhs, shift, out] = [RegisterId(0), RegisterId(1), RegisterId(2)];
    let unit = ExecutionUnit {
        entry_block_id: SirBlockId(0),
        register_map: [
            (
                lhs,
                RegisterType::Bit {
                    width: 64,
                    signed: false,
                },
            ),
            (
                shift,
                RegisterType::Bit {
                    width: 6,
                    signed: false,
                },
            ),
            (
                out,
                RegisterType::Bit {
                    width: 64,
                    signed: false,
                },
            ),
        ]
        .into_iter()
        .collect(),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: vec![],
                instructions: vec![
                    SIRInstruction::Load(lhs, region(0), SIROffset::Static(0), 64),
                    SIRInstruction::Load(shift, region(1), SIROffset::Static(0), 6),
                    SIRInstruction::Binary(out, lhs, BinaryOp::Shl, shift),
                    SIRInstruction::Store(region(2), SIROffset::Static(0), 64, out, vec![], vec![]),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
    };
    let layout = MemoryLayout {
        trace: None,
        settle: None,
        four_state: false,
        mode: MemoryLayoutMode::Packed,
        unpacked_arrays: Default::default(),
        offsets: [(addr(0), 0), (addr(1), 8), (addr(2), 16)]
            .into_iter()
            .collect(),
        widths: [(addr(0), 64), (addr(1), 6), (addr(2), 64)]
            .into_iter()
            .collect(),
        is_4states: [(addr(0), false), (addr(1), false), (addr(2), false)]
            .into_iter()
            .collect(),
        total_size: 24,
        working_offsets: Default::default(),
        working_base_offset: 24,
        sparse_offsets: Default::default(),
        sparse_base_offset: 24,
        sparse_layouts: Default::default(),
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

    let portable = X86BackendOptions {
        target_cpu: NativeTargetCpu::Portable,
        ..X86BackendOptions::default()
    };
    let emitted = crate::native::emit::emit_owned_prepared_eu(
        unit.clone(),
        &layout,
        false,
        "portable_shift",
        &portable,
        None,
        || false,
    )
    .unwrap();
    assert_eq!(emitted.required_image_features, 0);
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = vec![0u8; 64];
    state[..8].copy_from_slice(&0x1234u64.to_le_bytes());
    state[8] = 5;
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(
        u64::from_le_bytes(state[16..24].try_into().unwrap()),
        0x1234u64 << 5
    );

    let v3 = X86BackendOptions {
        target_cpu: NativeTargetCpu::X86_64V3,
        ..X86BackendOptions::default()
    };
    let emitted_v3 = crate::native::emit::emit_owned_prepared_eu(
        unit,
        &layout,
        false,
        "v3_shift",
        &v3,
        None,
        || false,
    )
    .unwrap();
    const FS_GS_MASK: u8 = (1 << 2) | (1 << 3);
    assert_eq!(emitted_v3.required_image_features & FS_GS_MASK, 0);
    assert_ne!(emitted_v3.required_image_features & IMAGE_FEATURE_BMI2, 0);
}

#[test]
fn vector_binary_ops_execute_both_lanes_without_gpr_roundtrips() {
    for op in [
        X86SimdBinaryOp::And,
        X86SimdBinaryOp::Or,
        X86SimdBinaryOp::Xor,
    ] {
        let mut function = MFunction::new(VRegAllocator::new(), Vec::new());
        let lhs = function.alloc_x86_vec();
        let rhs = function.alloc_x86_vec();
        let result = function.alloc_x86_vec();
        let mut block = MBlock::new(BlockId(0));
        block.push(MInst::X86Simd(X86SimdInst::Load128 {
            dst: lhs,
            base: BaseReg::SimState,
            offset: 0,
        }));
        block.push(MInst::X86Simd(X86SimdInst::Load128 {
            dst: rhs,
            base: BaseReg::SimState,
            offset: 16,
        }));
        block.push(MInst::X86Simd(X86SimdInst::Binary128 {
            op,
            dst: result,
            lhs,
            rhs,
        }));
        block.push(MInst::X86Simd(X86SimdInst::Store128 {
            base: BaseReg::SimState,
            offset: 32,
            src: result,
        }));
        block.push(MInst::Return);
        function.push_block(block);
        function.verify();

        let mut assignment = AssignmentMap::default();
        assignment.set_x86_vector(lhs, X86VectorLocation::Register(X86PhysVec(0)));
        assignment.set_x86_vector(rhs, X86VectorLocation::Register(X86PhysVec(1)));
        assignment.set_x86_vector(result, X86VectorLocation::Register(X86PhysVec(2)));
        let emitted = emit(&function, &assignment, 0).unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        let lhs_lanes: [u64; 2] = [0xf0f0_aaaa_5555_0f0f, 0x0123_4567_89ab_cdef];
        let rhs_lanes: [u64; 2] = [0x3333_ffff_0000_cccc, 0xfedc_ba98_7654_3210];
        let mut state = [0u8; 48];
        for (lane, value) in lhs_lanes.into_iter().enumerate() {
            state[lane * 8..lane * 8 + 8].copy_from_slice(&value.to_le_bytes());
        }
        for (lane, value) in rhs_lanes.into_iter().enumerate() {
            let offset = 16 + lane * 8;
            state[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }

        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        for lane in 0..2 {
            let offset = 32 + lane * 8;
            let actual = u64::from_le_bytes(state[offset..offset + 8].try_into().unwrap());
            let expected = match op {
                X86SimdBinaryOp::And => lhs_lanes[lane] & rhs_lanes[lane],
                X86SimdBinaryOp::Or => lhs_lanes[lane] | rhs_lanes[lane],
                X86SimdBinaryOp::Xor => lhs_lanes[lane] ^ rhs_lanes[lane],
            };
            assert_eq!(actual, expected, "{op:?}");
        }
    }
}
