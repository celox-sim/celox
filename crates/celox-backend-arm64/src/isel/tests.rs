mod floating;
mod partial_load;
mod planes;
mod reductions;
mod shifts;
mod slice;
mod strided;

use super::*;
use crate::{AbsoluteAddr, SIRValue};
use celox_design::{InstanceId, StateObjectId};
use celox_sir::BlockId as SirBlockId;
use celox_state_layout::MemoryLayoutMode;

fn layout_for(address: AbsoluteAddr, width: usize, four_state: bool) -> MemoryLayout {
    let plane_size = width.div_ceil(8);
    let total_size = plane_size * if four_state { 2 } else { 1 };
    MemoryLayout {
        trace: None,
        settle: None,
        four_state,
        mode: MemoryLayoutMode::Packed,
        unpacked_arrays: HashMap::default(),
        offsets: [(address, 0)].into_iter().collect(),
        widths: [(address, width)].into_iter().collect(),
        is_4states: [(address, four_state)].into_iter().collect(),
        total_size,
        working_offsets: HashMap::default(),
        working_base_offset: total_size,
        sparse_offsets: HashMap::default(),
        sparse_base_offset: total_size,
        sparse_layouts: HashMap::default(),
        sparse_active_bits_offset: total_size,
        sparse_active_capacity: 0,
        merged_total_size: total_size,
        triggered_bits_offset: total_size,
        triggered_bits_total_size: 0,
        scratch_base_offset: total_size,
        scratch_size: 0,
        runtime_event_capacity: 0,
        runtime_event_slot_size: 0,
        runtime_event_buffer_size: 0,
        runtime_event_site_layouts: Vec::new(),
        call_stack: None,
    }
}

fn scalar_store_unit(
    address: RegionedAbsoluteAddr,
    four_state: bool,
) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let lhs = RegisterId(0);
    let rhs = RegisterId(1);
    let result = RegisterId(2);
    let value = if four_state {
        SIRValue::new_four_state(2u8, 1u8)
    } else {
        SIRValue::new(2u8)
    };
    ExecutionUnit {
        entry_block_id: SirBlockId(0),
        blocks: [(
            SirBlockId(0),
            BasicBlock {
                id: SirBlockId(0),
                params: Vec::new(),
                instructions: vec![
                    SIRInstruction::Imm(lhs, value),
                    SIRInstruction::Imm(rhs, SIRValue::new(3u8)),
                    SIRInstruction::Binary(result, lhs, BinaryOp::Xor, rhs),
                    SIRInstruction::Store(
                        address,
                        SIROffset::Static(0),
                        8,
                        result,
                        Vec::new(),
                        Vec::new(),
                    ),
                ],
                terminator: SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: [lhs, rhs, result]
            .into_iter()
            .map(|register| {
                (
                    register,
                    if four_state {
                        RegisterType::Logic { width: 8 }
                    } else {
                        RegisterType::Bit {
                            width: 8,
                            signed: false,
                        }
                    },
                )
            })
            .collect(),
    }
}

#[test]
fn direct_pipeline_emits_two_state_aarch64_code() {
    let absolute = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: StateObjectId::default(),
    };
    let address = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, absolute);
    let layout = layout_for(absolute, 8, false);
    let unit = scalar_store_unit(address, false);

    let result =
        crate::scalar::emit_prepared_eu(&unit, &layout, false, "eval_comb", false, None, || false)
            .unwrap();

    assert!(!result.code.is_empty());
    assert_eq!(result.text_size % 4, 0);

    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    {
        let jit = crate::jit_mem::JitCode::new(&result.code).unwrap();
        let mut state = vec![0; layout.merged_total_size];
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state, [1]);
    }
}

#[test]
fn direct_pipeline_emits_four_state_aarch64_code() {
    let absolute = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: StateObjectId::default(),
    };
    let address = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, absolute);
    let layout = layout_for(absolute, 8, true);
    let unit = scalar_store_unit(address, true);

    let result =
        crate::scalar::emit_prepared_eu(&unit, &layout, true, "eval_comb", false, None, || false)
            .unwrap();

    assert!(!result.code.is_empty());
    assert_eq!(result.text_size % 4, 0);

    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    {
        let jit = crate::jit_mem::JitCode::new(&result.code).unwrap();
        let mut state = vec![0; layout.merged_total_size];
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state, [1, 1]);
    }
}

#[test]
fn guarded_signed_comparisons_preserve_operand_widths() {
    for width in [2, 8, 32, 63, 64] {
        for op in [BinaryOp::LtS, BinaryOp::LeS, BinaryOp::GtS, BinaryOp::GeS] {
            for comparison_first in [true, false] {
                check_guarded_comparison(width, op, comparison_first);
            }
        }
    }
}

fn check_guarded_comparison(width: usize, op: BinaryOp, comparison_first: bool) {
    let absolute = AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: StateObjectId(0),
    };
    let address = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, absolute);
    // Two 64-bit input slots followed by a guard byte and a result byte.
    let layout = layout_for(absolute, 144, false);
    let [lhs, rhs, guard, cmp, cond, yes, no, result] = std::array::from_fn(RegisterId);
    let (first, second) = if comparison_first {
        (cmp, guard)
    } else {
        (guard, cmp)
    };
    let block = BasicBlock {
        id: SirBlockId(0),
        params: vec![],
        instructions: vec![
            SIRInstruction::Load(lhs, address, SIROffset::Static(0), width),
            SIRInstruction::Load(rhs, address, SIROffset::Static(64), width),
            SIRInstruction::Load(guard, address, SIROffset::Static(128), 1),
            SIRInstruction::Binary(cmp, lhs, op, rhs),
            SIRInstruction::Binary(cond, first, BinaryOp::LogicAnd, second),
            SIRInstruction::Imm(yes, SIRValue::new(0xa5u8)),
            SIRInstruction::Imm(no, SIRValue::new(0x5au8)),
            SIRInstruction::Mux(result, cond, yes, no),
            SIRInstruction::Store(address, SIROffset::Static(136), 8, result, vec![], vec![]),
        ],
        terminator: SIRTerminator::Return,
    };
    let unit = ExecutionUnit {
        entry_block_id: block.id,
        blocks: [(block.id, block)].into_iter().collect(),
        register_map: [width, width, 1, 1, 1, 8, 8, 8]
            .into_iter()
            .enumerate()
            .map(|(i, width)| {
                (
                    RegisterId(i),
                    RegisterType::Bit {
                        width,
                        signed: false,
                    },
                )
            })
            .collect(),
    };
    unit.verify();
    let function = lower_execution_unit(&unit, &layout, false);
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|inst| matches!(inst, MInst::GuardedCmpSelect { .. }))
    );

    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    {
        let image = crate::scalar::emit_prepared_eu(
            &unit,
            &layout,
            false,
            "guarded_cmp",
            false,
            None,
            || false,
        )
        .unwrap();
        let jit = crate::jit_mem::JitCode::new(&image.code).unwrap();
        let mut state = vec![0; layout.merged_total_size];
        let sign = 1u64 << (width - 1);
        for (a, b) in [(0, sign), (sign, 0), (sign, sign), (sign - 1, sign)] {
            let lhs = (a << (64 - width)) as i64;
            let rhs = (b << (64 - width)) as i64;
            let expected = match op {
                BinaryOp::LtS => lhs < rhs,
                BinaryOp::LeS => lhs <= rhs,
                BinaryOp::GtS => lhs > rhs,
                BinaryOp::GeS => lhs >= rhs,
                _ => unreachable!(),
            };
            state[..8].copy_from_slice(&a.to_le_bytes());
            state[8..16].copy_from_slice(&b.to_le_bytes());
            for enabled in [1, 0] {
                state[16] = enabled;
                assert_eq!(unsafe { jit.call(&mut state) }, 0);
                let value = if enabled == 1 && expected { 0xa5 } else { 0x5a };
                assert_eq!(
                    state[17], value,
                    "{width} bits: {a} {op:?} {b}, guard {enabled}"
                );
            }
        }
    }
}
