use super::*;

#[test]
fn compiler_clock_hints_preserve_the_image_encoding() {
    #[derive(serde::Serialize)]
    struct LegacyClock {
        clock: u32,
        gate: Option<Vec<celox_design::GateOp<u32>>>,
    }
    let legacy = LegacyClock {
        clock: 1,
        gate: None,
    };
    let clock = celox_design::CombDerivedClock {
        clock: legacy.clock,
        gate: legacy.gate.clone(),
        inputs: Some(vec![1, 2, 3]),
    };
    let bytes = postcard::to_allocvec(&clock).unwrap();
    assert_eq!(bytes, postcard::to_allocvec(&legacy).unwrap());
    let decoded: celox_design::CombDerivedClock<u32> = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(decoded.clock, clock.clock);
    assert!(decoded.inputs.is_none());
}

#[test]
fn retention_uses_logical_ranges_for_packed_elements() {
    let address = AbsoluteAddr {
        instance_id: celox_design::InstanceId(0),
        var_id: celox_design::StateObjectId(0),
    };
    let offsets = [
        SIROffset::Static(0),
        SIROffset::PackedElements {
            bit_offset: 0,
            element_width: 4,
        },
    ];
    for store in &offsets {
        for load in &offsets {
            for width in [8, 32] {
                let mut b = Builder::new();
                let value = b.alloc_bit(32, false);
                let read = b.alloc_bit(32, false);
                b.emit(SIRInstruction::Imm(value, SIRValue::new(0u32)));
                b.emit(SIRInstruction::Store(
                    stable(address),
                    store.clone(),
                    width,
                    value,
                    vec![],
                    vec![],
                ));
                b.emit(SIRInstruction::Load(
                    read,
                    stable(address),
                    load.clone(),
                    32,
                ));
                b.seal_block(SIRTerminator::Return);
                let (blocks, register_map, _) = b.drain();
                let unit = Unit {
                    entry_block_id: celox_sir::BlockId(0),
                    blocks,
                    register_map,
                };
                assert_eq!(
                    retains_state(&[unit], &|a| a, &HashSet::from_iter([address])),
                    width < 32,
                    "store={store:?} load={load:?} width={width}"
                );
            }
        }
    }
}

#[test]
fn retention_joins_changed_ranges_across_units_and_branches() {
    let home = |id| AbsoluteAddr {
        instance_id: celox_design::InstanceId(0),
        var_id: celox_design::StateObjectId(id),
    };
    let store = |b: &mut Builder, id, start, width| {
        let v = b.alloc_bit(width, false);
        b.emit(SIRInstruction::Imm(v, SIRValue::new(0u32)));
        b.emit(SIRInstruction::Store(
            stable(home(id)),
            SIROffset::Static(start),
            width,
            v,
            vec![],
            vec![],
        ));
    };
    let mut b = Builder::new();
    // A large predecessor prefix, with different coverage at its tail.
    for id in 0..256 {
        store(&mut b, id, 0, 16);
    }
    store(&mut b, 256, 0, 8);
    store(&mut b, 257, 0, 8);
    let prefix = b.flush_eu().unwrap();

    let mut b = Builder::new();
    let cond = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Load(
        cond,
        stable(home(0)),
        SIROffset::Static(0),
        1,
    ));
    let a = b.new_block();
    let c = b.new_block();
    let both = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (a, vec![]),
        false_block: (c, vec![]),
    });
    b.switch_to_block(a);
    store(&mut b, 256, 8, 8);
    store(&mut b, 257, 8, 8);
    store(&mut b, 258, 0, 16);
    store(&mut b, 260, 0, 8);
    b.seal_block(SIRTerminator::Jump(both, vec![]));
    b.switch_to_block(c);
    store(&mut b, 256, 4, 12);
    store(&mut b, 257, 12, 4);
    store(&mut b, 259, 0, 16);
    store(&mut b, 260, 8, 8);
    b.seal_block(SIRTerminator::Jump(both, vec![]));
    b.switch_to_block(both);
    for id in 0..=260 {
        let dst = b.alloc_bit(16, false);
        b.emit(SIRInstruction::Load(
            dst,
            stable(home(id)),
            SIROffset::Static(0),
            16,
        ));
    }
    let join = b.flush_eu().unwrap();
    let stores = (0..=260).map(home).collect();
    let retained = retained_storage(&[prefix, join], &|addr| addr, &stores);
    assert_eq!(retained, HashSet::from_iter((257..=260).map(home)));
}
