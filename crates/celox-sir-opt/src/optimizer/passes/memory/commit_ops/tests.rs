use super::*;
use celox_design::StateObjectId as VarId;
use num_bigint::BigUint;

fn addr(region: u32) -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr {
        region,
        instance_id: InstanceId(0),
        var_id: VarId::from_raw(0),
    }
}

fn forwarding_eu(read_old_after: bool) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let stable = addr(STABLE_REGION);
    let working = addr(WORKING_REGION);
    let mut blocks = HashMap::default();
    blocks.insert(
        BlockId(0),
        BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![
                SIRInstruction::Store(
                    working,
                    SIROffset::Static(0),
                    8,
                    RegisterId(0),
                    Vec::new(),
                    Vec::new(),
                ),
                SIRInstruction::Commit(working, stable, SIROffset::Static(0), 8, Vec::new()),
            ],
            terminator: if read_old_after {
                SIRTerminator::Jump(BlockId(1), Vec::new())
            } else {
                SIRTerminator::Return
            },
        },
    );
    if read_old_after {
        blocks.insert(
            BlockId(1),
            BasicBlock {
                id: BlockId(1),
                params: Vec::new(),
                instructions: vec![SIRInstruction::Load(
                    RegisterId(1),
                    stable,
                    SIROffset::Static(0),
                    8,
                )],
                terminator: SIRTerminator::Return,
            },
        );
    }
    let mut register_map = HashMap::default();
    register_map.insert(RegisterId(0), RegisterType::Logic { width: 8 });
    register_map.insert(RegisterId(1), RegisterType::Logic { width: 8 });
    ExecutionUnit {
        blocks,
        entry_block_id: BlockId(0),
        register_map,
    }
}

#[test]
fn forwarding_remains_enabled_when_no_old_stable_read_follows() {
    let mut eu = forwarding_eu(false);
    let hazards = direct_stable_store_hazards(&eu);
    assert!(hazards.is_empty());
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    let instructions = &eu.blocks[&BlockId(0)].instructions;
    assert!(matches!(
        instructions.as_slice(),
        [SIRInstruction::Store(addr, ..)] if addr.region == STABLE_REGION
    ));
}

#[test]
fn forwarding_crosses_a_stable_read_after_publication() {
    let mut eu = forwarding_eu(true);
    let hazards = direct_stable_store_hazards(&eu);
    assert!(hazards.is_empty());
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    let instructions = &eu.blocks[&BlockId(0)].instructions;
    assert!(matches!(
        instructions.as_slice(),
        [SIRInstruction::Store(a, ..)] if a.region == STABLE_REGION
    ));
}

#[test]
fn forwarding_preserves_working_commit_when_old_stable_is_read_before_it() {
    let stable = addr(STABLE_REGION);
    let working = addr(WORKING_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions.insert(
        1,
        SIRInstruction::Load(RegisterId(1), stable, SIROffset::Static(0), 8),
    );

    let hazards = direct_stable_store_hazards(&eu);
    assert!(hazards.overlaps(stable.absolute_addr(), 0, 8));
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    let instructions = &eu.blocks[&BlockId(0)].instructions;
    assert!(matches!(instructions[0], SIRInstruction::Store(a, ..) if a == working));
    assert!(matches!(instructions[2], SIRInstruction::Commit(..)));
}

#[test]
fn publish_after_last_old_read_eliminates_the_pending_copy() {
    let stable = addr(STABLE_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions.insert(
        1,
        SIRInstruction::Load(RegisterId(1), stable, SIROffset::Static(0), 8),
    );
    schedule_pending_writes(std::slice::from_mut(&mut eu));
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    assert!(matches!(eu.blocks[&BlockId(0)].instructions.as_slice(),
        [SIRInstruction::Load(_, old, ..), SIRInstruction::Store(new, ..)]
        if *old == stable && *new == stable));
}

#[test]
fn pending_read_keeps_the_write_before_the_observer() {
    let mut eu = forwarding_eu(false);
    let block = eu.blocks.get_mut(&BlockId(0)).unwrap();
    block.instructions.splice(
        1..1,
        [
            SIRInstruction::Load(RegisterId(2), addr(WORKING_REGION), SIROffset::Static(0), 8),
            SIRInstruction::Load(RegisterId(1), addr(STABLE_REGION), SIROffset::Static(0), 8),
        ],
    );
    let before = block.instructions.clone();
    schedule_pending_writes(std::slice::from_mut(&mut eu));
    assert_eq!(eu.blocks[&BlockId(0)].instructions, before);
}

#[test]
fn a_working_observer_in_another_unit_requires_the_staged_value() {
    let mut writer = forwarding_eu(false);
    let block = writer.blocks.get_mut(&BlockId(0)).unwrap();
    block.instructions.insert(
        1,
        SIRInstruction::Load(RegisterId(1), addr(STABLE_REGION), SIROffset::Static(0), 8),
    );
    let original = block.instructions.clone();
    let mut observer = forwarding_eu(false);
    observer.blocks.get_mut(&BlockId(0)).unwrap().instructions = vec![SIRInstruction::Load(
        RegisterId(1),
        addr(WORKING_REGION),
        SIROffset::Static(0),
        8,
    )];
    let mut event = [writer, observer];
    schedule_pending_writes(&mut event);
    assert_eq!(event[0].blocks[&BlockId(0)].instructions, original);
}

#[test]
fn forwarding_ignores_a_later_read_of_a_disjoint_bit_range() {
    let stable = addr(STABLE_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions.insert(
        1,
        SIRInstruction::Load(RegisterId(1), stable, SIROffset::Static(8), 8),
    );

    let hazards = direct_stable_store_hazards(&eu);
    assert!(!hazards.overlaps(addr(STABLE_REGION).absolute_addr(), 0, 8));
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    let instructions = &eu.blocks[&BlockId(0)].instructions;
    assert!(
        matches!(instructions[0], SIRInstruction::Store(addr, ..) if addr.region == STABLE_REGION)
    );
    assert!(matches!(instructions[1], SIRInstruction::Load(..)));
}

#[test]
fn sparse_write_makes_an_old_stable_read_hazardous_until_publication() {
    let stable = addr(STABLE_REGION);
    let sparse = addr(SPARSE_WORKING_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions = vec![
        SIRInstruction::Store(
            sparse,
            SIROffset::Element {
                index: RegisterId(1),
                element_width: 8,
                bit_offset: 0,
                dynamic_bit_offset: None,
            },
            8,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Load(RegisterId(2), stable, SIROffset::Static(0), 8),
        SIRInstruction::Commit(sparse, stable, SIROffset::Static(0), 64, Vec::new()),
    ];
    eu.register_map
        .insert(RegisterId(2), RegisterType::Logic { width: 8 });

    let hazards = direct_stable_store_hazards(&eu);
    assert!(hazards.contains_addr(stable.absolute_addr()));
}

#[test]
fn sparse_publication_closes_the_old_stable_read_interval() {
    let stable = addr(STABLE_REGION);
    let sparse = addr(SPARSE_WORKING_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions = vec![
        SIRInstruction::Store(
            sparse,
            SIROffset::Element {
                index: RegisterId(1),
                element_width: 8,
                bit_offset: 0,
                dynamic_bit_offset: None,
            },
            8,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Commit(sparse, stable, SIROffset::Static(0), 64, Vec::new()),
        SIRInstruction::Load(RegisterId(2), stable, SIROffset::Static(0), 8),
    ];
    eu.register_map
        .insert(RegisterId(2), RegisterType::Logic { width: 8 });

    assert!(direct_stable_store_hazards(&eu).is_empty());
}

#[test]
fn stable_write_competing_with_an_unpublished_sparse_write_is_hazardous() {
    let stable = addr(STABLE_REGION);
    let sparse = addr(SPARSE_WORKING_REGION);
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions = vec![
        SIRInstruction::Store(
            sparse,
            SIROffset::Static(0),
            8,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Store(
            stable,
            SIROffset::Static(0),
            8,
            RegisterId(1),
            Vec::new(),
            Vec::new(),
        ),
        SIRInstruction::Commit(sparse, stable, SIROffset::Static(0), 64, Vec::new()),
    ];

    assert!(direct_stable_store_hazards(&eu).overlaps(stable.absolute_addr(), 0, 8));
}

#[test]
fn switch_predecessor_prevents_commit_sinking() {
    let stable = addr(STABLE_REGION);
    let working = addr(WORKING_REGION);
    let mut blocks = HashMap::default();
    blocks.insert(
        BlockId(0),
        BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: SIRTerminator::Switch {
                selector: RegisterId(0),
                cases: vec![SIRSwitchCase {
                    value: BigUint::from(0u8),
                    target: BlockId(2),
                }],
                default: BlockId(1),
            },
        },
    );
    blocks.insert(
        BlockId(1),
        BasicBlock {
            id: BlockId(1),
            params: Vec::new(),
            instructions: vec![SIRInstruction::Store(
                working,
                SIROffset::Static(0),
                8,
                RegisterId(1),
                Vec::new(),
                Vec::new(),
            )],
            terminator: SIRTerminator::Jump(BlockId(2), Vec::new()),
        },
    );
    let commit = SIRInstruction::Commit(working, stable, SIROffset::Static(0), 8, Vec::new());
    blocks.insert(
        BlockId(2),
        BasicBlock {
            id: BlockId(2),
            params: Vec::new(),
            instructions: vec![commit.clone()],
            terminator: SIRTerminator::Return,
        },
    );
    let mut eu = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map: [
            (
                RegisterId(0),
                RegisterType::Bit {
                    width: 1,
                    signed: false,
                },
            ),
            (RegisterId(1), RegisterType::Logic { width: 8 }),
        ]
        .into_iter()
        .collect(),
    };

    optimize_commit_sinking(&mut eu);

    assert_eq!(eu.blocks[&BlockId(2)].instructions, vec![commit]);
    assert!(matches!(
        eu.blocks[&BlockId(1)].instructions.as_slice(),
        [SIRInstruction::Store(address, ..)] if address.region == WORKING_REGION
    ));
}

/// Whether inline forwarding still publishes the staged store directly
/// when a call between it and its publication reads `reads` and writes
/// `writes`.
fn forwards_across_call(
    reads: Vec<RegionedAbsoluteAddr>,
    writes: Vec<RegionedAbsoluteAddr>,
) -> bool {
    let mut eu = forwarding_eu(false);
    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions.insert(
        1,
        SIRInstruction::Call {
            function: celox_sir::FunctionId(0),
            frame: RegisterId(0),
            args: Vec::new(),
            outputs: Vec::new(),
            dst: None,
            effects: std::sync::Arc::new(celox_sir::CallEffects {
                reads,
                writes,
                ..Default::default()
            }),
        },
    );
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    !eu.blocks[&BlockId(0)]
        .instructions
        .iter()
        .any(|instruction| matches!(instruction, SIRInstruction::Commit(..)))
}

#[test]
fn a_call_observing_or_replacing_staged_state_keeps_its_publication() {
    let (stable, working) = (addr(STABLE_REGION), addr(WORKING_REGION));
    // Reading the old STABLE value, or writing it, observes the early
    // publication; reading or writing the staged value sees what the
    // redirected store no longer stages.
    assert!(!forwards_across_call(vec![stable], Vec::new()));
    assert!(!forwards_across_call(Vec::new(), vec![stable]));
    assert!(!forwards_across_call(vec![working], Vec::new()));
    assert!(!forwards_across_call(Vec::new(), vec![working]));
    let other = RegionedAbsoluteAddr {
        var_id: VarId::from_raw(1),
        ..stable
    };
    assert!(forwards_across_call(vec![other], vec![other]));
}

fn publication(
    parts: usize,
    separate_block: bool,
    triggers: Vec<TriggerIdWithKind>,
) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let working = addr(WORKING_REGION);
    let stable = addr(STABLE_REGION);
    let mut entry = BasicBlock {
        id: BlockId(0),
        params: Vec::new(),
        instructions: vec![SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8))],
        terminator: SIRTerminator::Return,
    };
    for index in 0..parts {
        entry.instructions.push(SIRInstruction::Store(
            working,
            SIROffset::Static(4 * index),
            4,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        ));
    }
    let publish =
        SIRInstruction::Commit(working, stable, SIROffset::Static(0), 4 * parts, triggers);
    let mut blocks = HashMap::default();
    if separate_block {
        entry.terminator = SIRTerminator::Jump(BlockId(1), Vec::new());
        blocks.insert(
            BlockId(1),
            BasicBlock {
                id: BlockId(1),
                params: Vec::new(),
                instructions: vec![publish],
                terminator: SIRTerminator::Return,
            },
        );
    } else {
        entry.instructions.push(publish);
    }
    blocks.insert(entry.id, entry);
    let eu = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map: [(RegisterId(0), RegisterType::Logic { width: 4 })]
            .into_iter()
            .collect(),
    };
    assert_eq!(eu.verify_result(), Ok(()));
    eu
}

fn edge_trigger() -> Vec<TriggerIdWithKind> {
    vec![TriggerIdWithKind {
        id: 0,
        kind: DomainKind::ClockPosedge,
    }]
}

#[test]
fn splitting_preserves_triggered_publication() {
    let mut eu = publication(2, true, edge_trigger());
    let before = eu.blocks[&BlockId(1)].instructions.clone();
    split_wide_commits(&mut eu);
    assert_eq!(eu.blocks[&BlockId(1)].instructions, before);

    let mut plain = publication(2, true, Vec::new());
    split_wide_commits(&mut plain);
    assert_eq!(plain.verify_result(), Ok(()));
    assert!(matches!(
        plain.blocks[&BlockId(1)].instructions.as_slice(),
        [
            SIRInstruction::Commit(_, _, SIROffset::Static(0), 4, _),
            SIRInstruction::Commit(_, _, SIROffset::Static(4), 4, _),
        ]
    ));
}

#[test]
fn sinking_preserves_triggered_publication() {
    let mut eu = publication(1, true, edge_trigger());
    let before = eu.blocks[&BlockId(1)].instructions.clone();
    optimize_commit_sinking(&mut eu);
    assert_eq!(eu.blocks[&BlockId(1)].instructions, before);
}

#[test]
fn forwarding_preserves_triggered_publication() {
    let mut eu = publication(1, false, edge_trigger());
    let before = eu.blocks[&BlockId(0)].instructions.clone();
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    assert_eq!(eu.blocks[&BlockId(0)].instructions, before);
}

#[test]
fn sinking_uses_the_last_staged_value() {
    for in_merge in [false, true] {
        let mut eu = publication(1, true, Vec::new());
        let zero = RegisterId(1);
        eu.register_map
            .insert(zero, RegisterType::Logic { width: 4 });
        let entry = eu.blocks.get_mut(&BlockId(0)).unwrap();
        entry
            .instructions
            .push(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
        let overwrite = SIRInstruction::Store(
            addr(WORKING_REGION),
            if in_merge {
                SIROffset::Static(0)
            } else {
                SIROffset::Dynamic(zero)
            },
            4,
            zero,
            Vec::new(),
            Vec::new(),
        );
        if in_merge {
            eu.blocks
                .get_mut(&BlockId(1))
                .unwrap()
                .instructions
                .insert(0, overwrite);
        } else {
            entry.instructions.push(overwrite);
        }
        assert_eq!(eu.verify_result(), Ok(()));
        optimize_commit_sinking(&mut eu);
        assert!(matches!(
            eu.blocks[&BlockId(1)].instructions.last(),
            Some(SIRInstruction::Commit(..))
        ));
    }
}

#[test]
fn forwarding_preserves_local_reads_of_staged_state() {
    let mut eu = publication(1, false, Vec::new());
    let read = RegisterId(1);
    eu.register_map
        .insert(read, RegisterType::Logic { width: 4 });
    let code = &mut eu.blocks.get_mut(&BlockId(0)).unwrap().instructions;
    code.insert(
        2,
        SIRInstruction::Load(read, addr(WORKING_REGION), SIROffset::Static(0), 4),
    );
    code.push(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![read],
    });
    assert_eq!(eu.verify_result(), Ok(()));
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    assert!(matches!(
        eu.blocks[&BlockId(0)].instructions[1],
        SIRInstruction::Store(a, ..) if a.region == WORKING_REGION
    ));
}

#[test]
fn forwarding_keeps_working_reads_after_publication() {
    for in_next_unit in [false, true] {
        let mut writer = publication(1, false, Vec::new());
        let mut reader = writer.clone();
        if in_next_unit {
            reader
                .blocks
                .get_mut(&BlockId(0))
                .unwrap()
                .instructions
                .clear();
            reader.register_map.clear();
        }
        let unit = if in_next_unit {
            &mut reader
        } else {
            &mut writer
        };
        let read = RegisterId(1);
        unit.register_map
            .insert(read, RegisterType::Logic { width: 4 });
        unit.blocks
            .get_mut(&BlockId(0))
            .unwrap()
            .instructions
            .extend([
                SIRInstruction::Load(read, addr(WORKING_REGION), SIROffset::Static(0), 4),
                SIRInstruction::RuntimeEvent {
                    site_id: 0,
                    args: vec![read],
                },
            ]);
        assert_eq!(unit.verify_result(), Ok(()));
        let mut event = vec![writer];
        if in_next_unit {
            event.push(reader);
        }
        let (complete, _) = merge_sir_eus(&event);
        let hazards = direct_stable_store_hazards(&complete);
        let before = event[0].blocks[&BlockId(0)].instructions.clone();
        inline_commit_forwarding_with_hazards(&mut event[0], &hazards);
        assert_eq!(event[0].blocks[&BlockId(0)].instructions, before);
    }
}

#[test]
fn forwarding_keeps_a_second_publication_of_the_same_data() {
    let mut eu = publication(1, false, Vec::new());
    let code = &mut eu.blocks.get_mut(&BlockId(0)).unwrap().instructions;
    code.push(SIRInstruction::Commit(
        addr(WORKING_REGION),
        addr(STABLE_REGION),
        SIROffset::Static(0),
        4,
        edge_trigger(),
    ));
    assert_eq!(eu.verify_result(), Ok(()));
    let before = eu.blocks[&BlockId(0)].instructions.clone();
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    assert_eq!(eu.blocks[&BlockId(0)].instructions, before);
}

#[test]
fn sinking_keeps_publication_on_the_initial_entry() {
    let mut eu = publication(1, true, Vec::new());
    eu.entry_block_id = BlockId(1);
    eu.blocks.get_mut(&BlockId(1)).unwrap().terminator =
        SIRTerminator::Jump(BlockId(0), Vec::new());
    assert_eq!(eu.verify_result(), Ok(()));
    let before = eu.blocks[&BlockId(1)].instructions.clone();
    optimize_commit_sinking(&mut eu);
    assert_eq!(eu.blocks[&BlockId(1)].instructions, before);
}

#[test]
fn sinking_keeps_publication_on_a_self_edge() {
    let mut eu = publication(1, true, Vec::new());
    let block = eu.blocks.get_mut(&BlockId(1)).unwrap();
    block.terminator = SIRTerminator::Jump(BlockId(1), Vec::new());
    let read = RegisterId(1);
    let zero = RegisterId(2);
    for r in [read, zero] {
        eu.register_map.insert(r, RegisterType::Logic { width: 4 });
    }
    block.instructions.extend([
        SIRInstruction::Load(read, addr(STABLE_REGION), SIROffset::Static(0), 4),
        SIRInstruction::RuntimeEvent {
            site_id: 0,
            args: vec![read],
        },
        SIRInstruction::Imm(zero, SIRValue::new(0u8)),
        SIRInstruction::Store(
            addr(WORKING_REGION),
            SIROffset::Static(0),
            4,
            zero,
            Vec::new(),
            Vec::new(),
        ),
    ]);
    assert_eq!(eu.verify_result(), Ok(()));
    let before = eu.blocks[&BlockId(1)].instructions.clone();
    optimize_commit_sinking(&mut eu);
    assert_eq!(eu.blocks[&BlockId(1)].instructions, before);
}

#[test]
fn forwarding_preserves_the_old_value_for_capture() {
    let mut eu = publication(1, false, Vec::new());
    let code = &mut eu.blocks.get_mut(&BlockId(0)).unwrap().instructions;
    code.push(SIRInstruction::Store(
        addr(WORKING_REGION),
        SIROffset::Static(0),
        4,
        RegisterId(0),
        Vec::new(),
        vec![0],
    ));
    assert_eq!(eu.verify_result(), Ok(()));
    assert!(exclusive_working_reads(&eu).is_empty());
}

#[test]
fn forwarding_keeps_the_old_stable_byte_for_trigger_only_stores() {
    let mut eu = publication(1, false, Vec::new());
    let code = &mut eu.blocks.get_mut(&BlockId(0)).unwrap().instructions;
    code.insert(
        2,
        SIRInstruction::Store(
            addr(STABLE_REGION),
            SIROffset::Static(0),
            0,
            RegisterId(0),
            edge_trigger(),
            Vec::new(),
        ),
    );
    assert_eq!(eu.verify_result(), Ok(()));
    let before = eu.blocks[&BlockId(0)].instructions.clone();
    let hazards = direct_stable_store_hazards(&eu);
    inline_commit_forwarding_with_hazards(&mut eu, &hazards);
    assert_eq!(eu.blocks[&BlockId(0)].instructions, before);
}

#[test]
fn exclusive_reads_track_prior_wide_ranges_and_disjoint_fields() {
    let mut eu = publication(1, false, Vec::new());
    let source = addr(WORKING_REGION);
    let stable = addr(STABLE_REGION);
    let code = &mut eu.blocks.get_mut(&BlockId(0)).unwrap().instructions;
    code.pop();
    for (start, width) in [(0, 16), (2, 2), (6, 4), (16, 4), (20, 4)] {
        code.push(SIRInstruction::Commit(
            source,
            stable,
            SIROffset::Static(start),
            width,
            Vec::new(),
        ));
    }
    assert_eq!(eu.verify_result(), Ok(()));
    assert_eq!(
        exclusive_working_reads(&eu),
        [
            (source.absolute_addr(), 16, 20),
            (source.absolute_addr(), 20, 24)
        ]
        .into_iter()
        .collect(),
    );
}

#[test]
fn splitting_does_not_turn_an_alias_notification_into_an_empty_commit() {
    for offset in [0, 4, 8] {
        let mut eu = publication(2, true, Vec::new());
        let notify = SIRInstruction::Store(
            addr(WORKING_REGION),
            SIROffset::Static(offset),
            0,
            RegisterId(0),
            edge_trigger(),
            Vec::new(),
        );
        eu.blocks
            .get_mut(&BlockId(0))
            .unwrap()
            .instructions
            .insert(1, notify);
        assert_eq!(eu.verify_result(), Ok(()));
        let before = eu.blocks.clone();

        split_wide_commits(&mut eu);

        assert_eq!(eu.verify_result(), Ok(()));
        assert_eq!(
            eu.blocks[&BlockId(0)].instructions,
            before[&BlockId(0)].instructions
        );
        assert_eq!(
            eu.blocks[&BlockId(1)].instructions,
            before[&BlockId(1)].instructions
        );
    }
}
