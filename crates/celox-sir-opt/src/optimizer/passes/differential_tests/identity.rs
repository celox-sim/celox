// Differential tests for identity aliases in independently lowered observations.
use super::super::memory::pass_identity_store_bypass as bypass;
use super::*;

fn identity_design(entries: &[(Addr, usize)]) -> celox_design::ElaboratedDesign<AbsoluteAddr> {
    use celox_design::{ElaboratedDesign, PortTypeKind, VariableMetadata};

    let mut design = ElaboratedDesign::default();
    for &(address, width) in entries {
        design.state_objects.insert(
            address.absolute_addr(),
            VariableMetadata {
                width,
                is_4state: true,
                kind: DomainKind::Other,
                type_kind: PortTypeKind::Logic,
                array_dims: vec![],
                value_kind: Default::default(),
            },
        );
    }
    design
}

fn identity_comparison(a: Addr, b: Addr, compare: bool) -> (SIRBuilder<Addr>, RegisterId) {
    let mut builder = SIRBuilder::new();
    let before = compare.then(|| {
        let old = builder.alloc_logic(8);
        builder.emit(SIRInstruction::Load(old, b, SIROffset::Static(0), 8));
        old
    });
    let data = builder.alloc_logic(8);
    builder.emit(SIRInstruction::Imm(data, SIRValue::new(5u8)));
    builder.emit(SIRInstruction::Store(
        a,
        SIROffset::Static(0),
        8,
        data,
        vec![],
        vec![],
    ));
    let different = builder.alloc_bit(1, false);
    if let Some(old) = before {
        let now = builder.alloc_logic(8);
        builder.emit(SIRInstruction::Load(now, b, SIROffset::Static(0), 8));
        builder.emit(SIRInstruction::Binary(
            different,
            old,
            BinaryOp::NeCase,
            now,
        ));
    } else {
        builder.emit(SIRInstruction::Imm(different, SIRValue::new(0u8)));
    }
    (builder, different)
}

fn identity_observation(a: Addr, b: Addr, changed: Addr, parallel: bool) -> Unit {
    let (mut builder, different) = identity_comparison(a, b, parallel);
    builder.emit(SIRInstruction::Store(
        changed,
        SIROffset::Static(0),
        1,
        different,
        vec![],
        vec![],
    ));
    finish_identity(builder, a, b)
}

fn finish_identity(mut builder: SIRBuilder<Addr>, a: Addr, b: Addr) -> Unit {
    let value = builder.alloc_logic(8);
    builder.emit(SIRInstruction::Load(value, a, SIROffset::Static(0), 8));
    builder.emit(SIRInstruction::Store(
        b,
        SIROffset::Static(0),
        8,
        value,
        vec![],
        vec![],
    ));
    finish(builder)
}

#[test]
fn identity_rechecks_reads_in_each_observation() {
    let a = object(STABLE_REGION);
    let b = Addr {
        var_id: StateObjectId(1),
        ..a
    };
    let changed = Addr {
        var_id: StateObjectId(2),
        ..a
    };
    let design = identity_design(&[(a, 8), (b, 8), (changed, 1)]);
    for four in [false, true] {
        let observe = identity_observation(a, b, changed, false);
        let lane = identity_observation(a, b, changed, true);
        let expected = run(&observe, four);
        assert_eq!(expected.0, Ok(UnitExit::Return));
        assert_eq!(expected, run(&lane, four));
        assert_eq!(expected.1.read(&changed, 0, 1), SIRValue::new(0u8));
        let mut sir = SirProgram {
            updates: StateUpdates {
                observe: vec![observe],
                ..Default::default()
            },
            parallel: Some(ParallelSirProgram {
                lanes: 2,
                observe: vec![LaneUnit::new(0, lane)],
                events: Default::default(),
            }),
            processes: vec![],
            functions: vec![],
        };
        let mut program = crate::OptimizationContext {
            sir: &mut sir,
            design: &design,
            runtime_schema: &Default::default(),
            layout_requirements: &mut Default::default(),
        };
        let selected = bypass::optimize_program_identity_stores(&mut program, four);
        assert_eq!(selected.get(&b.absolute_addr()), Some(&a.absolute_addr()));
        program
            .layout_requirements
            .state_aliases_mut()
            .extend(selected);
        bypass::retain_final_identity_aliases(&mut program, four);
        let aliases = program.layout_requirements.state_aliases().clone();
        bypass::remove_final_identity_alias_stores(&mut program, &aliases, four);
        bypass::redirect_final_alias_accesses(&mut program, &aliases);
        let optimized = &program.sir.parallel.as_ref().unwrap().observe[0].unit;
        optimized.verify_result().unwrap();
        let actual = run(optimized, four);
        assert_eq!(actual.0, expected.0);
        assert_eq!(
            actual.1.read(&changed, 0, 1),
            expected.1.read(&changed, 0, 1)
        );
        assert!(!aliases.contains_key(&b.absolute_addr()));
        assert_eq!(actual, expected);
    }
}

fn check_identity_settle_compare(
    rejoin: bool,
    triggers: Vec<TriggerIdWithKind>,
    captures: Vec<u32>,
) {
    use celox_design::{RuntimeSchema, SettlePartitions};

    let a = object(STABLE_REGION);
    let addr = |id| Addr {
        var_id: StateObjectId(id),
        ..a
    };
    let (b, output, flags) = (addr(1), addr(2), addr(3));
    let design = identity_design(&[(a, 8), (b, 8), (output, 1), (flags, 16)]);
    let schema = RuntimeSchema {
        settle_partitions: Some(SettlePartitions {
            flags: flags.absolute_addr(),
            partitions: 1,
            marks: [a, b, output]
                .map(|address| (address.absolute_addr(), vec![0]))
                .into(),
            read_bits: vec![],
            waits: 0,
            copies: vec![(b.absolute_addr(), a.absolute_addr())],
            profile: false,
        }),
        ..Default::default()
    };
    for four in [false, true] {
        // Both loads of B precede its only write. The equality is independent
        // of the initial state, even when the intervening write changes A.
        let (mut builder, cond) = identity_comparison(a, b, true);
        let publish = builder.new_block();
        let write = builder.new_block();
        let join = builder.new_block();
        builder.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (publish, vec![]),
            false_block: (write, vec![]),
        });
        let resume = if rejoin { write } else { join };
        for (block, target, width, successor, notify, sites) in [
            (
                publish,
                flags,
                8,
                resume,
                triggers.clone(),
                captures.clone(),
            ),
            (write, output, 1, join, vec![], vec![]),
        ] {
            builder.switch_to_block(block);
            let one = builder.alloc_logic(width);
            builder.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
            builder.emit(SIRInstruction::Store(
                target,
                SIROffset::Static(0),
                width,
                one,
                notify,
                sites,
            ));
            builder.seal_block(SIRTerminator::Jump(successor, vec![]));
        }
        builder.switch_to_block(join);
        let observe = finish_identity(builder, a, b);
        let expected = run(&observe, four);
        assert_eq!(expected.0, Ok(UnitExit::Return));
        assert_eq!(expected.1.read(&output, 0, 1), SIRValue::new(1u8));
        let mut sir = SirProgram {
            updates: StateUpdates {
                observe: vec![observe],
                ..Default::default()
            },
            parallel: None,
            processes: vec![],
            functions: vec![],
        };
        let mut program = crate::OptimizationContext {
            sir: &mut sir,
            design: &design,
            runtime_schema: &schema,
            layout_requirements: &mut Default::default(),
        };
        let selected = bypass::optimize_program_identity_stores(&mut program, four);
        program
            .layout_requirements
            .state_aliases_mut()
            .insert(b.absolute_addr(), a.absolute_addr());
        bypass::retain_final_identity_aliases(&mut program, four);
        let aliases = program.layout_requirements.state_aliases().clone();
        bypass::remove_final_identity_alias_stores(&mut program, &aliases, four);
        bypass::redirect_final_alias_accesses(&mut program, &aliases);
        let optimized = &program.sir.updates.observe[0];
        optimized.verify_result().unwrap();
        let actual = run(optimized, four);
        assert_eq!(actual.1.read(&output, 0, 1), expected.1.read(&output, 0, 1));
        assert_eq!(actual.1.events, expected.1.events);
        assert_eq!(actual, expected);
        assert!(aliases.is_empty());
        assert_eq!(selected, aliases);
    }
}

#[test]
fn identity_settle_compare_must_rejoin_the_other_edge() {
    // Taking the flags-only side skips a design store.
    check_identity_settle_compare(false, vec![], vec![]);
}

#[test]
fn identity_settle_compare_cannot_enable_a_capture() {
    check_identity_settle_compare(true, vec![], vec![17]);
}

#[test]
fn identity_settle_compare_cannot_trigger_a_clock() {
    check_identity_settle_compare(
        true,
        vec![TriggerIdWithKind {
            kind: DomainKind::ClockPosedge,
            id: 3,
        }],
        vec![],
    );
}

#[test]
fn identity_chain_keeps_external_reads_at_the_previous_settle() {
    use celox_design::{RuntimeSchema, SettlePartitions};

    let a = object(STABLE_REGION);
    let addr = |id| Addr {
        var_id: StateObjectId(id),
        ..a
    };
    let (b, c, seen, flags) = (addr(1), addr(2), addr(3), addr(4));
    let design = identity_design(&[(a, 8), (b, 8), (c, 8), (seen, 8), (flags, 8)]);
    let schema = RuntimeSchema {
        settle_partitions: Some(SettlePartitions {
            flags: flags.absolute_addr(),
            partitions: 1,
            marks: [a, b, c]
                .map(|address| (address.absolute_addr(), vec![0]))
                .into(),
            read_bits: vec![],
            waits: 0,
            copies: vec![
                (b.absolute_addr(), a.absolute_addr()),
                (c.absolute_addr(), b.absolute_addr()),
            ],
            profile: false,
        }),
        ..Default::default()
    };
    let copy = |builder: &mut SIRBuilder<Addr>, dst, src| {
        let value = builder.alloc_logic(8);
        builder.emit(SIRInstruction::Load(value, src, SIROffset::Static(0), 8));
        builder.emit(SIRInstruction::Store(
            dst,
            SIROffset::Static(0),
            8,
            value,
            vec![],
            vec![],
        ));
    };
    for four in [false, true] {
        let mut settle = SIRBuilder::new();
        copy(&mut settle, b, a);
        copy(&mut settle, c, b);
        // No settle intervenes between the write to A and the read of C.
        let mut process = SIRBuilder::new();
        let new = process.alloc_logic(8);
        process.emit(SIRInstruction::Imm(new, SIRValue::new(5u8)));
        process.emit(SIRInstruction::Store(
            a,
            SIROffset::Static(0),
            8,
            new,
            vec![],
            vec![],
        ));
        copy(&mut process, seen, c);
        let mut sir = SirProgram {
            updates: StateUpdates {
                observe: vec![finish(settle)],
                ..Default::default()
            },
            parallel: None,
            processes: vec![finish(process)],
            functions: vec![],
        };
        let execute = |sir: &SirProgram| {
            let mut machine = Machine::default();
            [(); 2].map(|()| {
                for unit in [&sir.updates.observe[0], &sir.processes[0]] {
                    unit.verify_result().unwrap();
                    assert_eq!(
                        execute_unit(unit, &mut machine, &[], four),
                        Ok(UnitExit::Return)
                    );
                }
                machine.read(&seen, 0, 8)
            })
        };
        let expected = execute(&sir);
        assert_eq!(expected, [SIRValue::new(0u8), SIRValue::new(5u8)]);
        let mut program = crate::OptimizationContext {
            sir: &mut sir,
            design: &design,
            runtime_schema: &schema,
            layout_requirements: &mut Default::default(),
        };
        let selected = bypass::optimize_program_identity_stores(&mut program, four);
        // Recheck the entire proposal even if it was selected before
        // the process was present. C can still safely share B's home.
        program.layout_requirements.state_aliases_mut().extend([
            (b.absolute_addr(), a.absolute_addr()),
            (c.absolute_addr(), b.absolute_addr()),
        ]);
        bypass::retain_final_identity_aliases(&mut program, four);
        let aliases = program.layout_requirements.state_aliases().clone();
        bypass::remove_final_identity_alias_stores(&mut program, &aliases, four);
        bypass::redirect_final_alias_accesses(&mut program, &aliases);
        assert_eq!(execute(&sir), expected);
        assert_eq!(aliases, selected);
        assert_eq!(aliases.len(), 1);
        assert_eq!(aliases.get(&c.absolute_addr()), Some(&b.absolute_addr()));
    }
}
