use super::*;

#[test]
fn outlined_settles_borrow_only_unmodified_program_bodies() {
    let unit = |index| Unit {
        entry_block_id: celox_sir::BlockId(index),
        blocks: HashMap::default(),
        register_map: HashMap::default(),
    };
    let updates = UpdateBodies {
        observe: vec![unit(0), unit(1)],
        ..Default::default()
    };
    let settles = &updates.observe;
    let mut changed = settles[0].clone();
    changed.entry_block_id = celox_sir::BlockId(2);
    let mut bodies = vec![];
    let mut roles = vec![];
    for source in [&settles[1], &settles[0], &changed, &settles[1].clone()] {
        index_callee(&mut bodies, &mut roles, &updates, source, "settle");
    }
    assert_eq!(roles, ["settle"; 3]);
    let mut results = bodies.into_iter().map(|body| body.resolve(&updates));
    let mut first = results.next().unwrap();
    assert!(std::ptr::eq(first.as_ref(), &settles[1]));
    assert!(std::ptr::eq(results.next().unwrap().as_ref(), &settles[0]));
    assert_eq!(results.next().unwrap().as_ref(), &changed);
    // Private instrumentation of a borrowed writer leaves the replay
    // used by the interpreter and other stages unchanged.
    first.to_mut().entry_block_id = celox_sir::BlockId(4);
    assert_eq!(settles[1].entry_block_id, celox_sir::BlockId(1));
}

#[test]
fn outlined_event_bodies_keep_their_phase_and_position() {
    use celox_sir::UpdateEntry::{Publish, Sample, Transition};
    let address = |n| AbsoluteAddr {
        instance_id: celox_design::InstanceId(0),
        var_id: celox_design::StateObjectId(n),
    };
    let mut updates = UpdateBodies::default();
    for (n, entry) in [Transition, Sample, Publish].into_iter().enumerate() {
        let code = (0..2)
            .map(|j| Unit {
                entry_block_id: celox_sir::BlockId(n * 2 + j),
                blocks: HashMap::default(),
                register_map: HashMap::default(),
            })
            .collect();
        updates
            .events
            .entry(address(0))
            .or_default()
            .set(entry, code);
    }
    let mut bodies = Vec::new();
    let mut roles = Vec::new();
    let mut expected = Vec::new();
    for entry in [Publish, Transition, Sample] {
        for unit in updates.at(&address(0), entry).unwrap().iter().rev() {
            let i = index_callee(&mut bodies, &mut roles, &updates, unit, "event");
            assert_eq!(i as usize, expected.len());
            assert_eq!(
                index_callee(&mut bodies, &mut roles, &updates, &unit.clone(), "private"),
                i
            );
            expected.push(unit);
        }
    }
    assert_eq!(bodies.len(), 6);
    for (body, original) in bodies.into_iter().zip(expected) {
        let mut borrowed = body.resolve(&updates);
        assert!(std::ptr::eq(borrowed.as_ref(), original));
        borrowed.to_mut().entry_block_id = celox_sir::BlockId(99);
        assert_ne!(borrowed.entry_block_id, original.entry_block_id);
    }
}

#[cfg(hotspot_jit)]
#[test]
fn scheduler_event_units_borrow_the_same_domain_for_hotspot_planning() {
    let source = "module Top(input bit clk, input logic [7:0] d, output logic [7:0] q);
                    always_ff @(posedge clk) q<=d;
                endmodule";
    let options = crate::SimulatorOptions {
        emit_triggers: true,
        scheduler: crate::SchedulerMode::Compiled,
        ..Default::default()
    };
    let (program, _) = crate::compile_sv_to_sir(
        &[(source, std::path::Path::new("domains.sv"))],
        "Top",
        &[],
        &[],
        false,
        &Default::default(),
        None,
        None,
        None,
        None,
        &[],
        &options.optimize_options,
    )
    .unwrap();
    let program = program.into_laid_out(false);
    let slots = &program
        .runtime
        .runtime_schema
        .scheduler
        .as_ref()
        .unwrap()
        .slots;
    let owned = Plan::new(&program, slots, true).unwrap();
    let borrowed = Plan::for_hotspot(&program, slots, true).unwrap();
    assert_eq!(owned.event_bindings(), borrowed.event_bindings());
    let mut found = false;
    for (a, b) in owned.events.iter().zip(&borrowed.events) {
        assert_eq!(a.eval_apply, b.eval_apply);
        assert_eq!(a.eval_only, b.eval_only);
        assert_eq!(a.apply, b.apply);
        if !b.eval_apply.is_empty() {
            let original = program
                .sir
                .updates
                .at(&b.canonical, celox_sir::UpdateEntry::Transition)
                .unwrap();
            assert!(std::ptr::eq(b.eval_apply.as_ref(), original.as_slice()));
            assert!(!std::ptr::eq(a.eval_apply.as_ref(), original.as_slice()));
            found = true;
        }
    }
    assert!(found);
}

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
