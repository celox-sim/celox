use super::*;

/// Differential test: the offset-indexed `AvailableStores` must select
/// exactly the same covering slots as a brute-force scan over every
/// tracked slot (the previous linear-scan implementation).
#[test]
fn available_stores_covering_selection_matches_brute_force_scan() {
    fn naive_find_best_covering_value(
        available: &HashMap<MemorySlot, VReg>,
        base: BaseReg,
        offset: i32,
        size: OpSize,
    ) -> Option<(MemorySlot, VReg)> {
        let load_start = i64::from(offset);
        let load_end = load_start + i64::from(size.bytes());
        available
            .iter()
            .filter_map(|(slot, &src)| {
                if slot.base != base {
                    return None;
                }
                let value_start = i64::from(slot.offset);
                let value_end = value_start + i64::from(slot.size.bytes());
                (value_start <= load_start && load_end <= value_end).then_some((*slot, src))
            })
            .min_by_key(|(slot, src)| {
                (
                    slot.size.bytes(),
                    load_start - i64::from(slot.offset),
                    slot.offset,
                    src.0,
                )
            })
    }

    // Small xorshift PRNG keeps this deterministic without external deps.
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    let bases = [BaseReg::SimState, BaseReg::StackFrame];
    let sizes = [OpSize::S8, OpSize::S16, OpSize::S32, OpSize::S64];
    for _round in 0..400 {
        let mut indexed = AvailableStores::default();
        let mut naive: HashMap<MemorySlot, VReg> = HashMap::default();
        for step in 0..120 {
            match next() % 5 {
                0 | 1 => {
                    let base = bases[(next() % 2) as usize];
                    let offset = (next() % 64) as i32 - 8;
                    let size = sizes[(next() % 4) as usize];
                    let value = VReg((next() % 1_000) as u32);
                    indexed.insert(base, offset, size, value);
                    naive.insert(MemorySlot { base, offset, size }, value);
                }
                2 => {
                    let base = bases[(next() % 2) as usize];
                    let offset = (next() % 64) as i32 - 8;
                    let size = sizes[(next() % 4) as usize];
                    indexed.invalidate_slot(base, offset, size);
                    let Some((start, end)) = byte_range(offset, size.bytes() as usize) else {
                        naive.retain(|slot, _| slot.base != base);
                        continue;
                    };
                    naive.retain(|slot, _| {
                        if slot.base != base {
                            return true;
                        }
                        let slot_start = i64::from(slot.offset);
                        let slot_end = slot_start + i64::from(slot.size.bytes());
                        slot_end <= start || end <= slot_start
                    });
                }
                3 => {
                    let offset = (next() % 64) as i32 - 8;
                    let byte_len = (next() % 9) as usize;
                    indexed.invalidate_byte_range(BaseReg::SimState, offset, byte_len);
                    let Some((start, end)) = byte_range(offset, byte_len) else {
                        naive.retain(|slot, _| slot.base != BaseReg::SimState);
                        continue;
                    };
                    naive.retain(|slot, _| {
                        if slot.base != BaseReg::SimState {
                            return true;
                        }
                        let slot_start = i64::from(slot.offset);
                        let slot_end = slot_start + i64::from(slot.size.bytes());
                        slot_end <= start || end <= slot_start
                    });
                }
                _ => {
                    indexed.clear();
                    naive.clear();
                }
            }

            // After every mutation, compare full-content and coverage
            // queries across all loads.
            let contents: Vec<_> = naive.iter().collect();
            assert_eq!(
                contents.len(),
                indexed.slots.values().map(BTreeMap::len).sum::<usize>()
            );
            for (slot, &value) in &naive {
                assert_eq!(indexed.get(slot.base, slot.offset, slot.size), Some(value));
            }
            for base in bases {
                for load_offset in -12..72 {
                    for &load_size in &sizes {
                        let expected =
                            naive_find_best_covering_value(&naive, base, load_offset, load_size);
                        let found =
                            find_best_covering_value(&indexed, base, load_offset, load_size);
                        assert_eq!(
                            found, expected,
                            "coverage mismatch at base={base:?} offset={load_offset} size={load_size:?}"
                        );
                    }
                }
            }
            let _ = step;
        }
    }
}

#[test]
fn partial_store_positions_survive_sparse_and_repeated_writes() {
    for live in [false, true] {
        let mut func = partial_store_round_trip(false, true);
        let block = &mut func.blocks[0];
        // Make the instruction positions different from the ordinals
        // of both writes. The older write sets a lower bound on where
        // the wide load may move.
        let older = block.insts[4].clone();
        block.insts.insert(4, older);
        block.insts.splice(
            0..0,
            (0..512).map(|_| MInst::LoadImm {
                dst: func.vregs.alloc(),
                value: 12,
            }),
        );
        func.spill_descs
            .resize(func.vregs.count() as usize, SpillDesc::transient());
        if live {
            forward_live_partial_stores(&mut func);
        } else {
            promote_partial_store_round_trips(&mut func);
        }
        let insts = &func.blocks[0].insts;
        let first = insts
            .iter()
            .position(|i| {
                matches!(
                    i,
                    MInst::Store {
                        offset: 100,
                        size: OpSize::S8,
                        ..
                    }
                )
            })
            .unwrap();
        let wide = insts
            .iter()
            .position(|i| {
                matches!(
                    i,
                    MInst::Load {
                        offset: 100,
                        size: OpSize::S64,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(wide > first);
        assert_eq!(
            insts
                .iter()
                .filter(|i| matches!(
                    i,
                    MInst::Store {
                        offset: 100,
                        size: OpSize::S8,
                        ..
                    }
                ))
                .count(),
            if live { 2 } else { 1 }
        );
        assert!(
            !insts
                .iter()
                .any(|i| matches!(i, MInst::Load { dst: VReg(4), .. }))
        );
    }
}

#[test]
fn promotes_dead_partial_store_through_its_only_wide_observer() {
    let mut func = partial_store_round_trip(false, true);
    promote_partial_store_round_trips(&mut func);

    assert!(matches!(
        func.blocks[0].insts[0],
        MInst::Load {
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S64,
            ..
        }
    ));
    assert_eq!(
        func.blocks[0]
            .insts
            .iter()
            .filter(|inst| matches!(
                inst,
                MInst::Store {
                    size: OpSize::S8,
                    ..
                }
            ))
            .count(),
        0
    );
    assert_eq!(
        func.blocks[0]
            .insts
            .iter()
            .filter(|inst| matches!(
                inst,
                MInst::Load {
                    size: OpSize::S64,
                    ..
                }
            ))
            .count(),
        1
    );
    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::AndImm32 {
            src: VReg(2),
            imm: 7,
            ..
        }
    )));
    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::AndImm32 {
            src: VReg(3),
            imm: 0xff,
            ..
        }
    )));
    assert!(matches!(
        func.blocks[0].insts.last(),
        Some(MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            src: VReg(4),
            size: OpSize::S64,
        })
    ));
}

#[test]
fn recovers_partial_insert_when_store_provenance_is_stale() {
    let mut func = partial_store_round_trip(false, true);
    func.spill_descs[3].state_insert = None;
    promote_partial_store_round_trips(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::AndImm32 {
            src: VReg(2),
            imm: 7,
            ..
        }
    )));
    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::AndImm32 {
            src: VReg(3),
            imm: 0xff,
            ..
        }
    )));
}

#[test]
fn keeps_partial_store_observed_again_before_covering_overwrite() {
    let mut func = partial_store_round_trip(true, true);
    promote_partial_store_round_trips(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S8,
            ..
        }
    )));
}

#[test]
fn keeps_partial_store_live_at_block_exit() {
    let mut func = partial_store_round_trip(false, false);
    promote_partial_store_round_trips(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S8,
            ..
        }
    )));
}

fn compile(mut function: MFunction) -> (crate::native::jit_mem::JitCode, usize) {
    use crate::native::{emit, jit_mem::JitCode, mir_legalize, regalloc};
    mir_legalize::legalize(&mut function);
    let allocation = regalloc::run_regalloc(&mut function).unwrap();
    let emitted = emit::emit(
        &function,
        &allocation.assignment,
        allocation.spill_frame_size,
    )
    .unwrap();
    (
        JitCode::new(&emitted.code).unwrap(),
        emitted.required_state_size.max(128) as usize,
    )
}

#[test]
fn partial_insert_needs_the_same_old_bytes_at_the_store() {
    for provenance in [false, true] {
        for case in 0..3 {
            let mut original = partial_store_round_trip(false, true);
            if !provenance {
                original.spill_descs[3].state_insert = None;
            }
            let block = &mut original.blocks[0];
            match case {
                // The old high five bits are from before this write.
                0 => block.insts.insert(
                    4,
                    MInst::Store {
                        base: BaseReg::SimState,
                        offset: 100,
                        src: VReg(2),
                        size: OpSize::S8,
                    },
                ),
                1 => block.insts.insert(
                    4,
                    MInst::MemFill {
                        dst_offset: 100,
                        byte_len: 1,
                        value: 0x50,
                    },
                ),
                _ => {
                    let MInst::Load { offset, .. } = &mut block.insts[0] else {
                        unreachable!()
                    };
                    *offset = 101;
                }
            }
            block.push(MInst::Return);
            let mut optimized = original.clone();
            promote_partial_store_round_trips(&mut optimized);
            optimized.verify();
            let (before, before_size) = compile(original);
            let (after, after_size) = compile(optimized);
            let mut left = vec![0u8; before_size.max(after_size)];
            left[100..102].copy_from_slice(&[0xa8, 0x38]);
            let mut right = left.clone();
            assert_eq!(unsafe { before.call(&mut left) }, 0);
            assert_eq!(unsafe { after.call(&mut right) }, 0);
            assert_eq!(left[100], if case == 2 { 0x3d } else { 0xad });
            assert_eq!(
                left[100], right[100],
                "provenance={provenance}, case={case}"
            );
            assert_eq!(&left[..128], &right[..128]);
        }
    }
}

#[test]
fn forwards_live_partial_stores_without_losing_later_observers() {
    for provenance in [false, true] {
        for barrier in [false, true] {
            let mut original = partial_store_round_trip(true, false);
            if !provenance {
                original.spill_descs[3].state_insert = None;
            }
            if barrier {
                original.blocks[0].insts.insert(
                    5,
                    MInst::MemFill {
                        dst_offset: 101,
                        byte_len: 1,
                        value: 0xa5,
                    },
                );
            }
            original.blocks[0].push(MInst::Store {
                base: BaseReg::SimState,
                offset: 0,
                src: VReg(4),
                size: OpSize::S64,
            });
            original.blocks[0].push(MInst::Store {
                base: BaseReg::SimState,
                offset: 8,
                src: VReg(5),
                size: OpSize::S64,
            });
            original.blocks[0].push(MInst::Return);
            let mut optimized = original.clone();
            forward_live_partial_stores(&mut optimized);
            optimized.verify();
            assert_eq!(
                optimized.blocks[0]
                    .insts
                    .iter()
                    .filter(|inst| matches!(
                        inst,
                        MInst::Store {
                            offset: 100,
                            size: OpSize::S8,
                            ..
                        }
                    ))
                    .count(),
                1
            );
            assert_eq!(
                optimized.blocks[0]
                    .insts
                    .iter()
                    .any(|inst| matches!(inst, MInst::Load { dst: VReg(4), .. })),
                barrier
            );
            let (before, before_size) = compile(original);
            let (after, after_size) = compile(optimized);
            for value in [0u64, 1, 0x0123_4567_89ab_cdef, u64::MAX] {
                let mut left = vec![0u8; before_size.max(after_size)];
                left[100..108].copy_from_slice(&value.to_le_bytes());
                let mut right = left.clone();
                assert_eq!(unsafe { before.call(&mut left) }, 0);
                assert_eq!(unsafe { after.call(&mut right) }, 0);
                assert_eq!(&left[..128], &right[..128]);
            }
        }
    }
}

#[test]
fn promotes_disjoint_partial_stores_in_program_order() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 0x12,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 100,
                src: VReg(0),
                size: OpSize::S8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 0x34,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 101,
                src: VReg(1),
                size: OpSize::S8,
            },
            MInst::Load {
                dst: VReg(2),
                base: BaseReg::SimState,
                offset: 100,
                size: OpSize::S64,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 100,
                src: VReg(2),
                size: OpSize::S64,
            },
        ],
        3,
    );
    promote_partial_store_round_trips(&mut func);

    assert_eq!(
        func.blocks[0]
            .insts
            .iter()
            .filter(|inst| matches!(
                inst,
                MInst::Store {
                    size: OpSize::S8,
                    ..
                }
            ))
            .count(),
        0
    );
    assert!(
        func.blocks[0]
            .insts
            .iter()
            .any(|inst| matches!(inst, MInst::ShlImm { imm: 8, .. }))
    );
}

#[test]
fn recovers_nonzero_bit_insert_without_assuming_padding_is_zero() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 100,
                size: OpSize::S8,
            },
            MInst::AndImm {
                dst: VReg(1),
                src: VReg(0),
                imm: !0x38,
            },
            MInst::LoadImm {
                dst: VReg(2),
                value: 5,
            },
            MInst::ShlImm {
                dst: VReg(3),
                src: VReg(2),
                imm: 3,
            },
            MInst::Or {
                dst: VReg(4),
                lhs: VReg(1),
                rhs: VReg(3),
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 100,
                src: VReg(4),
                size: OpSize::S8,
            },
            MInst::Load {
                dst: VReg(5),
                base: BaseReg::SimState,
                offset: 100,
                size: OpSize::S64,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 100,
                src: VReg(5),
                size: OpSize::S64,
            },
        ],
        6,
    );
    promote_partial_store_round_trips(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::ShlImm {
            src: VReg(2),
            imm: 3,
            ..
        }
    )));
    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::AndImm32 {
            src: VReg(4),
            imm: 0xff,
            ..
        }
    )));
}

#[test]
fn keeps_partial_store_across_unknown_direct_alias() {
    let mut func = partial_store_round_trip(false, true);
    func.blocks[0].insts.insert(
        5,
        MInst::StoreIndexed {
            base: BaseReg::SimState,
            offset: 0,
            index: VReg(2),
            src: VReg(2),
            size: OpSize::S8,
            alias_range: None,
        },
    );
    promote_partial_store_round_trips(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S8,
            ..
        }
    )));
}

#[test]
fn bounded_disjoint_indexed_read_does_not_block_dead_store_elimination() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 1,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(0),
                size: OpSize::S8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 0,
            },
            MInst::LoadIndexed {
                dst: VReg(2),
                base: BaseReg::SimState,
                offset: 64,
                index: VReg(1),
                scale: 1,
                size: OpSize::S8,
                alias_range: MemoryAliasRange::new(64, 8),
            },
            MInst::LoadImm {
                dst: VReg(3),
                value: 2,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(3),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        4,
    );

    eliminate_redundant_local_stores(&mut func);

    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(0),
            size: OpSize::S8,
        }
    )));
    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(3),
            size: OpSize::S8,
        }
    )));
}

#[test]
fn bounded_overlapping_indexed_read_keeps_preceding_store() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 1,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(0),
                size: OpSize::S8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 0,
            },
            MInst::LoadIndexed {
                dst: VReg(2),
                base: BaseReg::SimState,
                offset: 16,
                index: VReg(1),
                scale: 1,
                size: OpSize::S8,
                alias_range: MemoryAliasRange::new(16, 8),
            },
            MInst::LoadImm {
                dst: VReg(3),
                value: 2,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(3),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        4,
    );

    eliminate_redundant_local_stores(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(0),
            size: OpSize::S8,
        }
    )));
    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(3),
            size: OpSize::S8,
        }
    )));
}

#[test]
fn indirect_read_does_not_block_direct_state_dead_store_elimination() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 1,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(0),
                size: OpSize::S8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 0,
            },
            MInst::LoadPtr {
                dst: VReg(2),
                ptr: VReg(1),
                offset: 0,
                size: OpSize::S8,
            },
            MInst::LoadImm {
                dst: VReg(3),
                value: 2,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(3),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        4,
    );

    eliminate_redundant_local_stores(&mut func);

    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(0),
            size: OpSize::S8,
        }
    )));
    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: VReg(3),
            size: OpSize::S8,
        }
    )));
}

#[test]
fn partial_store_overlay_never_publishes_an_incomplete_plan() {
    let mut original = partial_store_round_trip(false, false);
    // Include a second field to exercise the intermediate OR, a shift
    // and the non-encodable clear mask for a high byte.
    original.blocks[0].insts.insert(
        5,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 107,
            src: VReg(2),
            size: OpSize::S8,
        },
    );
    let mut success = original.clone();
    forward_live_partial_stores(&mut success);
    let needed = success.vregs.count() - original.vregs.count();
    assert_eq!(needed, 8);
    assert_eq!(success.spill_descs.len(), success.vregs.count() as usize);
    assert!(matches!(
        success.blocks[0].insts.last(),
        Some(MInst::Or { dst: VReg(4), .. })
    ));

    for free in 0..needed {
        let mut func = original.clone();
        func.vregs.set_next_for_test(u32::MAX - free);
        func.spill_descs[4] = SpillDesc::remat(123);
        forward_live_partial_stores(&mut func);

        assert_eq!(func.vregs.count(), u32::MAX - free);
        assert_eq!(func.spill_descs.len(), original.spill_descs.len());
        assert!(matches!(
            func.spill_descs[4].kind,
            SpillKind::Remat { value: 123 }
        ));
        assert_eq!(func.blocks[0].insts, original.blocks[0].insts);
    }
}

#[test]
fn keep_the_partial_load_if_no_shift_register_is_available() {
    for offset in [i32::MIN, i32::MAX - 7] {
        let mut func = make_func(
            vec![
                MInst::Load {
                    dst: VReg(0),
                    base: BaseReg::SimState,
                    offset,
                    size: OpSize::S64,
                },
                MInst::Load {
                    dst: VReg(1),
                    base: BaseReg::SimState,
                    offset: offset + 7,
                    size: OpSize::S8,
                },
                MInst::Load {
                    dst: VReg(2),
                    base: BaseReg::SimState,
                    offset: offset + 7,
                    size: OpSize::S8,
                },
            ],
            3,
        );
        func.vregs.set_next_for_test(u32::MAX);
        forward_local_store_loads(&mut func);

        // The retained read can itself forward without allocating a helper.
        assert_eq!(func.vregs.count(), u32::MAX);
        assert_eq!(func.spill_descs.len(), 3);
        assert!(matches!(
            &func.blocks[0].insts[..],
            [
                MInst::Load { dst: VReg(0), .. },
                MInst::Load { dst: VReg(1), offset: off, .. },
                MInst::AndImm { dst: VReg(2), src: VReg(1), imm: 0xff },
            ] if *off == offset + 7
        ));
    }
}

#[test]
fn partial_load_uses_smallest_covering_value() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 6,
                size: OpSize::S16,
            },
            MInst::Load {
                dst: VReg(1),
                base: BaseReg::SimState,
                offset: 0,
                size: OpSize::S64,
            },
            MInst::Load {
                dst: VReg(2),
                base: BaseReg::SimState,
                offset: 7,
                size: OpSize::S8,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 16,
                src: VReg(2),
                size: OpSize::S8,
            },
            MInst::Return,
        ],
        3,
    );

    forward_local_store_loads(&mut func);

    let insts = &func.blocks[0].insts;
    assert!(insts.iter().any(|inst| matches!(
        inst,
        MInst::ShrImm {
            src: VReg(0),
            imm: 8,
            ..
        }
    )));
    assert!(!insts.iter().any(|inst| matches!(
        inst,
        MInst::ShrImm {
            src: VReg(1),
            imm: 56,
            ..
        }
    )));
}

#[test]
fn memcopy_destination_invalidates_local_load_forwarding() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 16,
                size: OpSize::S64,
            },
            MInst::MemCopy {
                src_offset: 64,
                dst_offset: 16,
                byte_len: 8,
            },
            MInst::Load {
                dst: VReg(1),
                base: BaseReg::SimState,
                offset: 16,
                size: OpSize::S64,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 96,
                src: VReg(1),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        2,
    );

    forward_local_store_loads(&mut func);

    assert!(matches!(
        func.blocks[0].insts[2],
        MInst::Load {
            dst: VReg(1),
            base: BaseReg::SimState,
            offset: 16,
            size: OpSize::S64,
        }
    ));
}

#[test]
fn memcopy_preserves_nonoverlapping_local_load_forwarding() {
    let mut func = make_func(
        vec![
            MInst::Load {
                dst: VReg(0),
                base: BaseReg::SimState,
                offset: 80,
                size: OpSize::S64,
            },
            MInst::MemCopy {
                src_offset: 64,
                dst_offset: 16,
                byte_len: 8,
            },
            MInst::Load {
                dst: VReg(1),
                base: BaseReg::SimState,
                offset: 80,
                size: OpSize::S64,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 96,
                src: VReg(1),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        2,
    );

    forward_local_store_loads(&mut func);

    assert!(matches!(
        func.blocks[0].insts[2],
        MInst::Mov {
            dst: VReg(1),
            src: VReg(0),
        }
    ));
}

#[test]
fn flag_publication_observes_both_condition_and_target_memory() {
    for (predicate, byte_len) in [
        (
            BranchPredicate::MemoryNonZero {
                base: BaseReg::StackFrame,
                offset: 8,
                size: OpSize::S32,
            },
            4,
        ),
        (
            BranchPredicate::MemoryRangeNonZero {
                base: BaseReg::StackFrame,
                offset: 8,
                byte_len: 32,
            },
            32,
        ),
    ] {
        for (base, offset, keep) in [
            (BaseReg::StackFrame, 7, false),
            (BaseReg::StackFrame, 8, true),
            (BaseReg::StackFrame, 8 + byte_len - 1, true),
            (BaseReg::StackFrame, 8 + byte_len, false),
            (BaseReg::SimState, 0, true),
        ] {
            let store = |src| MInst::Store {
                base,
                offset,
                src,
                size: OpSize::S8,
            };
            let mut func = make_func(
                vec![
                    MInst::LoadImm {
                        dst: VReg(0),
                        value: 1,
                    },
                    store(VReg(0)),
                    MInst::BranchlessFlagPublish {
                        cond: None,
                        predicate: Some(predicate),
                        invert: false,
                        scratch: VReg(1),
                        targets: Box::new([(0, OpSize::S8)]),
                    },
                    MInst::LoadImm {
                        dst: VReg(2),
                        value: 0,
                    },
                    store(VReg(2)),
                    MInst::Return,
                ],
                3,
            );
            func.verify();
            eliminate_redundant_local_stores(&mut func);
            func.verify();
            assert_eq!(
                func.blocks[0]
                    .insts
                    .iter()
                    .any(|inst| matches!(inst, MInst::Store { src: VReg(0), .. })),
                keep,
                "{predicate:?} {base:?} {offset}",
            );
        }
    }
}

#[test]
fn memcopy_source_read_keeps_preceding_store_live() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 1,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 64,
                src: VReg(0),
                size: OpSize::S64,
            },
            MInst::MemCopy {
                src_offset: 64,
                dst_offset: 16,
                byte_len: 8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 2,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 64,
                src: VReg(1),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        2,
    );

    eliminate_redundant_local_stores(&mut func);

    assert!(func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 64,
            src: VReg(0),
            size: OpSize::S64,
        }
    )));
}

#[test]
fn memcopy_preserves_nonoverlapping_dead_store_elimination() {
    let mut func = make_func(
        vec![
            MInst::LoadImm {
                dst: VReg(0),
                value: 1,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 80,
                src: VReg(0),
                size: OpSize::S64,
            },
            MInst::MemCopy {
                src_offset: 64,
                dst_offset: 16,
                byte_len: 8,
            },
            MInst::LoadImm {
                dst: VReg(1),
                value: 2,
            },
            MInst::Store {
                base: BaseReg::SimState,
                offset: 80,
                src: VReg(1),
                size: OpSize::S64,
            },
            MInst::Return,
        ],
        2,
    );

    eliminate_redundant_local_stores(&mut func);

    assert!(!func.blocks[0].insts.iter().any(|inst| matches!(
        inst,
        MInst::Store {
            base: BaseReg::SimState,
            offset: 80,
            src: VReg(0),
            size: OpSize::S64,
        }
    )));
}

/// A candidate window that is empty or wholly outside the i32 domain
/// must never clamp into a nonempty in-domain window: an S8 store at
/// `i32::MAX` does not cover an S64 load at the same offset even though
/// both window endpoints clamp to `i32::MAX`.
#[test]
fn find_best_covering_value_ignores_windows_empty_or_outside_i32_domain() {
    let mut available = AvailableStores::default();
    available.insert(BaseReg::SimState, i32::MAX, OpSize::S8, VReg(7));
    assert_eq!(
        find_best_covering_value(&available, BaseReg::SimState, i32::MAX, OpSize::S64),
        None,
    );
    available.clear();
    available.insert(BaseReg::SimState, i32::MIN, OpSize::S8, VReg(7));
    assert_eq!(
        find_best_covering_value(&available, BaseReg::SimState, i32::MIN, OpSize::S64),
        None,
    );
    assert_eq!(
        clamped_key_range(0, -1),
        None,
        "empty windows stay empty under clamping",
    );
}

fn partial_store_round_trip(extra_read: bool, final_store: bool) -> MFunction {
    let mut insts = vec![
        MInst::Load {
            dst: VReg(0),
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S8,
        },
        MInst::AndImm {
            dst: VReg(1),
            src: VReg(0),
            imm: !7,
        },
        MInst::LoadImm {
            dst: VReg(2),
            value: 5,
        },
        MInst::Or {
            dst: VReg(3),
            lhs: VReg(1),
            rhs: VReg(2),
        },
        MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            src: VReg(3),
            size: OpSize::S8,
        },
        MInst::Load {
            dst: VReg(4),
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S64,
        },
    ];
    if extra_read {
        insts.push(MInst::Load {
            dst: VReg(5),
            base: BaseReg::SimState,
            offset: 100,
            size: OpSize::S8,
        });
    }
    if final_store {
        insts.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 100,
            src: VReg(4),
            size: OpSize::S64,
        });
    }
    let mut func = make_func(insts, 6);
    func.spill_descs[3] = SpillDesc::transient().with_state_insert(VReg(2), 0, 3);
    func
}
