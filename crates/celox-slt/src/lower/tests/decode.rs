use super::*;
use crate::decode::reduce_two_state_decodes;

fn arm(
    arena: &mut SLTNodeArena<u32>,
    selector: NodeId,
    label: u64,
    value: NodeId,
    tail: NodeId,
) -> NodeId {
    let label = constant(arena, label, crate::get_width(selector, arena));
    let cond = arena
        .alloc(SLTNode::Binary(selector, BinaryOp::Eq, label))
        .unwrap();
    arena
        .alloc(SLTNode::Mux {
            cond,
            then_expr: value,
            else_expr: tail,
        })
        .unwrap()
}

#[test]
fn decoder_groups_preserve_priority_and_the_default_for_every_selector() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 6);
    let values = [0, 11, 22, 33].map(|v| constant(&mut arena, v, 8));
    // An intervening default-valued row masks a duplicate label. The two
    // repeated nondefault groups exercise both a masked compare and a bitmap.
    let rows = [
        (0, 1),
        (1, 1),
        (2, 1),
        (3, 1),
        (4, 0),
        (4, 3),
        (7, 2),
        (18, 2),
        (63, 2),
        (12, 3),
    ];
    let mut root = values[0];
    for &(label, index) in rows.iter().rev() {
        root = arm(&mut arena, selector, label, values[index], root);
    }
    reduce_two_state_decodes(&mut arena, std::iter::once(&mut root)).unwrap();
    let nodes = crate::canon::reachable(&arena, [root]);
    assert_eq!(
        nodes
            .iter()
            .filter(|&&n| matches!(arena.get(n), SLTNode::Mux { .. }))
            .count(),
        3
    );
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let eu = finish_lowering(builder);
    for label in 0..64u64 {
        let memory = [(
            0,
            TestSIRValue {
                payload: label.into(),
                mask: 0u8.into(),
            },
        )]
        .into_iter()
        .collect();
        let out = execute_fold_group_sir_with_memory(&eu, &memory);
        let index = rows.iter().find(|&&(n, _)| label == n).map_or(0, |r| r.1);
        assert_eq!(
            out[&result].payload,
            BigUint::from([0u8, 11, 22, 33][index])
        );
    }
}

#[test]
fn shared_decode_suffix_remains_a_single_value() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 8);
    let a = input(&mut arena, 1, 8);
    let b = input(&mut arena, 2, 8);
    let inner = arm(&mut arena, selector, 2, a, b);
    let suffix = arm(&mut arena, selector, 1, a, inner);
    let outer = arm(&mut arena, selector, 0, b, suffix);
    let mut roots = [outer, suffix];
    reduce_two_state_decodes(&mut arena, &mut roots).unwrap();
    assert_ne!(roots[1], suffix);
    assert!(
        matches!(arena.get(roots[0]), SLTNode::Mux { else_expr, .. } if *else_expr == roots[1])
    );
}

#[test]
fn masked_literal_and_unequal_width_arms_keep_their_tests() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 2);
    let a = constant(&mut arena, 7, 8);
    let b = constant(&mut arena, 0, 8);
    let tail = arm(&mut arena, selector, 0, a, b);
    let wildcard = arena
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 2, false))
        .unwrap();
    let cmp = arena
        .alloc(SLTNode::Binary(selector, BinaryOp::EqWildcard, wildcard))
        .unwrap();
    let wide = constant(&mut arena, 0, 16);
    let unknown = arena
        .alloc(SLTNode::Mux {
            cond: cmp,
            then_expr: a,
            else_expr: tail,
        })
        .unwrap();
    let mixed = arm(&mut arena, selector, 1, wide, tail);
    for original in [unknown, mixed] {
        let mut root = original;
        reduce_two_state_decodes(&mut arena, std::iter::once(&mut root)).unwrap();
        assert_eq!(root, original);
    }
}

#[test]
fn four_state_transition_keeps_the_selector_bits_of_each_comparison() {
    use crate::next_state::{NextStateForm, Publication, ValueRoot, lower_transition};

    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 2);
    let active = input(&mut arena, 1, 8);
    let idle = input(&mut arena, 2, 8);
    let tail = arm(&mut arena, selector, 0, active, idle);
    let value = arm(&mut arena, selector, 1, active, tail);
    let form = NextStateForm {
        roots: vec![ValueRoot {
            enable: None,
            target: 3,
            access: BitAccess::new(0, 7),
            value,
        }],
        ports: vec![],
    };

    for (four_state, expected) in [(true, 2), (false, 1)] {
        let unit = lower_transition(
            &arena,
            &form,
            Publication::Direct,
            four_state,
            |id, _| id,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            instruction_count(&unit, |i| matches!(
                i,
                SIRInstruction::Binary(_, _, BinaryOp::Eq, _)
            )),
            expected
        );
    }
}

#[test]
fn full_width_labels_compare_all_64_bits() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 64);
    let yes = constant(&mut arena, 1, 1);
    let no = constant(&mut arena, 0, 1);
    let labels = [0, 1u64 << 63, u64::MAX];
    let mut root = no;
    for label in labels {
        root = arm(&mut arena, selector, label, yes, root);
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    for label in [0, 1, 1 << 63, (1 << 63) - 1, u64::MAX] {
        let memory = [(
            0,
            TestSIRValue {
                payload: label.into(),
                mask: 0u8.into(),
            },
        )]
        .into_iter()
        .collect();
        let values = execute_fold_group_sir_with_memory(&unit, &memory);
        assert_eq!(
            values[&result].payload,
            BigUint::from(u8::from(labels.contains(&label)))
        );
    }
}

#[test]
fn small_constant_lookup_keeps_its_individual_rows() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 2);
    let a = constant(&mut arena, 3, 4);
    let b = constant(&mut arena, 12, 4);
    let default = constant(&mut arena, 15, 4);
    let tail = arm(&mut arena, selector, 1, a, default);
    let tail = arm(&mut arena, selector, 2, b, tail);
    let original = arm(&mut arena, selector, 0, a, tail);
    let mut root = original;
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert_eq!(root, original);
}

#[test]
fn shallow_state_transitions_fit_in_a_small_byte_table() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 3);
    let states = [0, 1, 2, 3, 7].map(|v| constant(&mut arena, v, 3));
    let mut root = states[4];
    for state in (0..4).rev() {
        let enable = input(&mut arena, state as u32 + 1, 1);
        let next = arena
            .alloc(SLTNode::Mux {
                cond: enable,
                then_expr: states[(state + 1) % 4],
                else_expr: states[state],
            })
            .unwrap();
        root = arm(&mut arena, selector, state as u64, next, root);
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    assert!(unit.blocks.values().all(|b| {
        !b.instructions
            .iter()
            .any(|i| matches!(i, SIRInstruction::Mux(..)))
    }));
    for bits in 0..128u8 {
        let state = bits & 7;
        let enables = bits >> 3;
        let memory = (0..5)
            .map(|i| {
                let value = if i == 0 {
                    state
                } else {
                    (enables >> (i - 1)) & 1
                };
                (
                    i,
                    TestSIRValue {
                        payload: value.into(),
                        mask: 0u8.into(),
                    },
                )
            })
            .collect();
        let expected = if state >= 4 {
            7
        } else {
            (state + ((enables >> state) & 1)) % 4
        };
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
            expected.into()
        );
    }
}

#[test]
fn state_table_matches_every_control_word_including_the_unlisted_state() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 3);
    let mut controls = [1, 2, 3, 4, 5, 6, 7].map(|address| input(&mut arena, address, 1));
    // A local enable is already an input. The other two factors can be
    // supplied together, keeping the eight raw controls within seven bits.
    let global_b = input(&mut arena, 8, 1);
    let enabled_b = arena
        .alloc(SLTNode::Binary(controls[0], BinaryOp::And, global_b))
        .unwrap();
    controls[6] = arena
        .alloc(SLTNode::Binary(controls[6], BinaryOp::And, enabled_b))
        .unwrap();
    let states = [0, 1, 2, 3, 4, 5, 6, 7].map(|state| constant(&mut arena, state, 3));
    let rest = arena
        .alloc(SLTNode::Binary(controls[1], BinaryOp::Or, controls[2]))
        .unwrap();
    let either = arena
        .alloc(SLTNode::Binary(controls[0], BinaryOp::Or, rest))
        .unwrap();
    let mut root = states[5];
    for state in (0..7).rev() {
        let other = (state + 1) % 7;
        let inner = arena
            .alloc(SLTNode::Mux {
                cond: controls[other],
                then_expr: states[(state + 2) % 8],
                else_expr: states[state],
            })
            .unwrap();
        let condition = if state == 6 { either } else { controls[state] };
        let next = arena
            .alloc(SLTNode::Mux {
                cond: condition,
                then_expr: states[(state + 3) % 8],
                else_expr: inner,
            })
            .unwrap();
        root = arm(&mut arena, selector, state as u64, next, root);
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert!(matches!(arena.get(root), SLTNode::Slice { .. }));
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let scalar = celox_sir::byte_lookup::scalarize(&unit, false);
    assert!(matches!(scalar, std::borrow::Cow::Owned(_)));
    assert!(scalar.register_map.values().all(|ty| ty.width() <= 64));
    scalar.verify();
    for control in 0..256usize {
        let flags = (control & 63) | (usize::from(control & 0xc1 == 0xc1) << 6);
        for state in 0..8usize {
            let memory = (0..9)
                .map(|i| {
                    let bits = if i == 0 {
                        state
                    } else {
                        (control >> (i - 1)) & 1
                    };
                    (
                        i as u32,
                        TestSIRValue {
                            payload: bits.into(),
                            mask: 0u8.into(),
                        },
                    )
                })
                .collect();
            let request = if state == 6 {
                flags & 7 != 0
            } else {
                flags & (1 << state) != 0
            };
            let expected = if state == 7 {
                5
            } else if request {
                (state + 3) % 8
            } else if flags & (1 << ((state + 1) % 7)) != 0 {
                (state + 2) % 8
            } else {
                state
            };
            for code in [&unit, scalar.as_ref()] {
                let values = execute_fold_group_sir_with_memory(code, &memory);
                assert_eq!(
                    values[&result].payload,
                    expected.into(),
                    "state {state}, controls {control}"
                );
            }
        }
    }
}

fn multi_label_arm(
    arena: &mut SLTNodeArena<u32>,
    selector: NodeId,
    labels: &[u64],
    value: NodeId,
    tail: NodeId,
) -> NodeId {
    let width = crate::get_width(selector, arena);
    let mut cond = None;
    for &label in labels {
        let literal = constant(arena, label, width);
        let eq = arena
            .alloc(SLTNode::Binary(selector, BinaryOp::EqCase, literal))
            .unwrap();
        let eq = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, eq))
            .unwrap();
        cond = Some(match cond {
            None => eq,
            Some(prev) => arena
                .alloc(SLTNode::Binary(prev, BinaryOp::LogicOr, eq))
                .unwrap(),
        });
    }
    arena
        .alloc(SLTNode::Mux {
            cond: cond.unwrap(),
            then_expr: value,
            else_expr: tail,
        })
        .unwrap()
}

#[test]
fn multi_label_decode_preserves_priority_and_holes_across_prefixes() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 8);
    let data = input(&mut arena, 1, 8);
    let fallback = constant(&mut arena, 0, 8);
    let second = constant(&mut arena, 19, 8);
    let first_labels: Vec<_> = (16..32).chain(144..160).collect();
    let second_labels: Vec<_> = (24..40).chain(220..228).collect();
    let last = multi_label_arm(&mut arena, selector, &second_labels, second, fallback);
    let middle = multi_label_arm(&mut arena, selector, &first_labels, data, last);
    // The first item selects the default explicitly for two later matches.
    let original = multi_label_arm(&mut arena, selector, &[19, 222], fallback, middle);
    let mut root = original;
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert_ne!(root, original);
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let mut baseline = SIRBuilder::new();
    SLTToSIRLowerer::new(false).lower(&mut baseline, original, &arena, &mut Default::default());
    let instructions = |unit: &ExecutionUnit<u32>| {
        unit.blocks
            .values()
            .map(|block| block.instructions.len())
            .sum::<usize>()
    };
    assert!(instructions(&unit) < instructions(&finish_lowering(baseline)));
    for address in 0..256 {
        let expected: u8 = if [19, 222].contains(&address) {
            0
        } else if first_labels.contains(&address) {
            71
        } else if second_labels.contains(&address) {
            19
        } else {
            0
        };
        let memory = [(0, address), (1, 71)]
            .into_iter()
            .map(|(addr, v)| {
                (
                    addr,
                    TestSIRValue {
                        payload: v.into(),
                        mask: 0u8.into(),
                    },
                )
            })
            .collect();
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
            BigUint::from(expected),
            "address {address}"
        );
    }
}

#[test]
fn multi_label_decode_checks_all_high_selector_bits() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 64);
    let yes = constant(&mut arena, 1, 1);
    let no = constant(&mut arena, 0, 1);
    let bases = [0u64, 1 << 63, u64::MAX - 63];
    let labels = bases
        .into_iter()
        .flat_map(|base| [0, 2, 5, 8, 17, 31, 41, 63].map(|low| base + low))
        .collect::<Vec<_>>();
    let original = multi_label_arm(&mut arena, selector, &labels, yes, no);
    let mut root = original;
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    for base in bases.into_iter().chain([64, 1 << 62, (1 << 63) + 64]) {
        for low in 0..64 {
            let addr = base + low;
            let memory = [(
                0,
                TestSIRValue {
                    payload: addr.into(),
                    mask: 0u8.into(),
                },
            )]
            .into_iter()
            .collect();
            let value = execute_fold_group_sir_with_memory(&unit, &memory);
            assert_eq!(
                value[&result].payload,
                BigUint::from(u8::from(labels.contains(&addr))),
                "selector {addr:#x}"
            );
        }
    }
}

#[test]
fn dense_input_bank_selects_each_register_and_preserves_holes_and_priority() {
    let mut arena = SLTNodeArena::new();
    let addr = input(&mut arena, 0, 4);
    let enable = input(&mut arena, 1, 1);
    let zero = constant(&mut arena, 0, 4);
    let selector = arena
        .alloc(SLTNode::Mux {
            cond: enable,
            then_expr: addr,
            else_expr: zero,
        })
        .unwrap();
    // The default clears an unknown bit. Removing its cast along with the
    // redundant casts on the scalar inputs would produce the wrong value.
    let literal = arena
        .alloc(SLTNode::Constant(255u8.into(), 4u8.into(), 8, false))
        .unwrap();
    let mut root = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, literal))
        .unwrap();
    let shadowed = input(&mut arena, 31, 8);
    root = arm(&mut arena, selector, 3, shadowed, root);
    for label in (0..12).rev().filter(|&label| label != 6) {
        let value = input(&mut arena, 2 + label as u32, 8);
        let value = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, value))
            .unwrap();
        root = arm(&mut arena, selector, label, value, root);
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let nodes = crate::canon::reachable(&arena, [root]);
    assert!(
        !nodes
            .iter()
            .any(|&n| matches!(arena.get(n), SLTNode::Binary(_, BinaryOp::Eq, _)))
    );
    let mut builder = SIRBuilder::new();
    let reg =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let entry = &unit.blocks[&unit.entry_block_id];
    let SIRTerminator::Switch { cases, default, .. } = &entry.terminator else {
        panic!("expected the register address to select a single load");
    };
    assert!(
        entry
            .instructions
            .iter()
            .all(|inst| !matches!(inst, SIRInstruction::Load(_, address, ..) if *address >= 2))
    );
    for target in cases.iter().map(|case| case.target).chain([*default]) {
        let block = &unit.blocks[&target];
        assert!(
            block
                .instructions
                .iter()
                .filter(|inst| matches!(inst, SIRInstruction::Load(..)))
                .count()
                <= 1
        );
        assert!(matches!(block.terminator, SIRTerminator::Jump(..)));
    }
    for word in 0..16u32 {
        for enabled in [0u32, 1] {
            let memory = (0..32)
                .map(|n| {
                    let value = match n {
                        0 => word,
                        1 => enabled,
                        _ => n + 53,
                    };
                    (
                        n,
                        TestSIRValue {
                            payload: value.into(),
                            mask: 0u8.into(),
                        },
                    )
                })
                .collect();
            let address = if enabled == 0 { 0 } else { word };
            let expected = if address < 12 && address != 6 {
                55 + address
            } else {
                251
            };
            assert_eq!(
                execute_fold_group_sir_with_memory(&unit, &memory)[&reg].payload,
                BigUint::from(expected)
            );
        }
    }
}

#[test]
fn dense_input_bank_keeps_priority_for_a_possibly_unknown_selector() {
    let mut arena = SLTNodeArena::new();
    let addr = input(&mut arena, 0, 4);
    let enable = input(&mut arena, 1, 1);
    let unknown = arena
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 4, false))
        .unwrap();
    let selector = arena
        .alloc(SLTNode::Mux {
            cond: enable,
            then_expr: addr,
            else_expr: unknown,
        })
        .unwrap();
    let mut root = constant(&mut arena, 0, 8);
    for label in 0..12 {
        let value = input(&mut arena, 2 + label as u32, 8);
        root = arm(&mut arena, selector, label, value, root);
    }
    let original = root;
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert_eq!(root, original);
}

#[test]
fn input_bank_respects_materialized_selector_bits_and_four_state_muxes() {
    let mut arena = SLTNodeArena::new();
    let selector = input(&mut arena, 0, 3);
    let mut bank: Vec<_> = (1..=8).map(|id| input(&mut arena, id, 8)).collect();
    let mut bits = Vec::new();
    for bit in 0..3 {
        let cond = arena
            .alloc(SLTNode::Slice {
                expr: selector,
                access: BitAccess::new(bit, bit),
            })
            .unwrap();
        bits.push(cond);
        bank = bank
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                arena
                    .alloc(SLTNode::Mux {
                        cond,
                        then_expr: pair[1],
                        else_expr: pair[0],
                    })
                    .unwrap()
            })
            .collect();
    }
    for four_state in [false, true] {
        let mut builder = SIRBuilder::new();
        let mut cache = crate::HashMap::default();
        if !four_state {
            // Capture the low selector bit before the current memory snapshot.
            let saved = builder.alloc_bit(1, false);
            builder.emit(SIRInstruction::Imm(saved, SIRValue::new(0u8)));
            cache.insert(bits[0], saved);
        }
        let value =
            SLTToSIRLowerer::new(four_state).lower(&mut builder, bank[0], &arena, &mut cache);
        let unit = finish_lowering(builder);
        assert!(
            unit.blocks
                .values()
                .all(|block| !matches!(block.terminator, SIRTerminator::Switch { .. }))
        );
        let memory = (0..=8)
            .map(|id| {
                (
                    id,
                    TestSIRValue {
                        payload: (if id == 0 { 7 } else { id }).into(),
                        mask: 0u8.into(),
                    },
                )
            })
            .collect();
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&value].payload,
            BigUint::from(if four_state { 8u8 } else { 7 })
        );
    }
}

#[test]
fn one_hot_masked_or_mux_with_common_guard_lowers_to_switch() {
    let mut arena = SLTNodeArena::new();
    let raddr = input(&mut arena, 0, 5);
    let rden = input(&mut arena, 1, 1);
    let bank = input(&mut arena, 2, 1);
    let bank_zero = constant(&mut arena, 0, 1);
    let bank_match = arena
        .alloc(SLTNode::Binary(bank, BinaryOp::Eq, bank_zero))
        .unwrap();
    let mut root = constant(&mut arena, 0, 32);
    for j in 1u32..32 {
        let idx = constant(&mut arena, j as u64, 5);
        let addr_match = arena
            .alloc(SLTNode::Binary(raddr, BinaryOp::Eq, idx))
            .unwrap();
        let p0 = arena
            .alloc(SLTNode::Binary(rden, BinaryOp::And, addr_match))
            .unwrap();
        let pred = arena
            .alloc(SLTNode::Binary(p0, BinaryOp::And, bank_match))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(pred, 1); 32])).unwrap();
        let gpr = input(&mut arena, 10 + j, 32);
        let term = arena
            .alloc(SLTNode::Binary(mask, BinaryOp::And, gpr))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, term))
            .unwrap();
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    assert!(
        unit.blocks
            .values()
            .any(|block| matches!(block.terminator, SIRTerminator::Switch { .. }))
    );

    for en in [0u8, 1] {
        for b in [0u8, 1] {
            for addr in 0u32..32 {
                let mut memory: crate::HashMap<u32, TestSIRValue> = (1u32..32)
                    .map(|j| {
                        (
                            10 + j,
                            TestSIRValue {
                                payload: (0x1000u32 + j * 17).into(),
                                mask: 0u8.into(),
                            },
                        )
                    })
                    .collect();
                memory.insert(
                    0,
                    TestSIRValue {
                        payload: addr.into(),
                        mask: 0u8.into(),
                    },
                );
                memory.insert(
                    1,
                    TestSIRValue {
                        payload: en.into(),
                        mask: 0u8.into(),
                    },
                );
                memory.insert(
                    2,
                    TestSIRValue {
                        payload: b.into(),
                        mask: 0u8.into(),
                    },
                );
                let expected = if en == 1 && b == 0 && addr >= 1 {
                    0x1000u32 + addr * 17
                } else {
                    0
                };
                assert_eq!(
                    execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
                    expected.into()
                );
            }
        }
    }
}

#[test]
fn one_hot_masked_or_mux_merges_duplicate_labels_and_preserves_residual() {
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 3);
    let extra_en = input(&mut arena, 1, 1);
    let residual = input(&mut arena, 2, 8);
    let mut root = residual;
    for label in 1u32..=6 {
        let lit = constant(&mut arena, label as u64, 3);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(cmp, 1); 8])).unwrap();
        let val = input(&mut arena, 10 + label, 8);
        let term = arena
            .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, term))
            .unwrap();
    }
    // Add a duplicate label=3 arm gated by `extra_en`.
    let lit3 = constant(&mut arena, 3, 3);
    let cmp3 = arena
        .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit3))
        .unwrap();
    let pred3 = arena
        .alloc(SLTNode::Binary(cmp3, BinaryOp::And, extra_en))
        .unwrap();
    let mask3 = arena.alloc(SLTNode::Concat(vec![(pred3, 1); 8])).unwrap();
    let val3_dup = input(&mut arena, 30, 8);
    let term3_dup = arena
        .alloc(SLTNode::Binary(mask3, BinaryOp::And, val3_dup))
        .unwrap();
    root = arena
        .alloc(SLTNode::Binary(root, BinaryOp::Or, term3_dup))
        .unwrap();

    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    assert!(
        unit.blocks
            .values()
            .any(|block| matches!(block.terminator, SIRTerminator::Switch { .. }))
    );

    for en in [0u8, 1] {
        for s in 0u32..8 {
            let mut memory: crate::HashMap<u32, TestSIRValue> = (1u32..=6)
                .map(|label| {
                    (
                        10 + label,
                        TestSIRValue {
                            payload: (1u8 << (label - 1)).into(),
                            mask: 0u8.into(),
                        },
                    )
                })
                .collect();
            memory.insert(
                0,
                TestSIRValue {
                    payload: s.into(),
                    mask: 0u8.into(),
                },
            );
            memory.insert(
                1,
                TestSIRValue {
                    payload: en.into(),
                    mask: 0u8.into(),
                },
            );
            memory.insert(
                2,
                TestSIRValue {
                    payload: 0x80u8.into(),
                    mask: 0u8.into(),
                },
            );
            memory.insert(
                30,
                TestSIRValue {
                    payload: 0x40u8.into(),
                    mask: 0u8.into(),
                },
            );
            let mut expected = 0x80u8;
            if (1..=6).contains(&s) {
                expected |= 1u8 << (s - 1);
            }
            if s == 3 && en == 1 {
                expected |= 0x40;
            }
            assert_eq!(
                execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
                expected.into()
            );
        }
    }
}

#[test]
fn one_hot_zero_ext_selector_unwraps_exact_width_and_rejects_truncation() {
    for (sel_width, expect_switch) in [(4usize, true), (8usize, false)] {
        let mut arena = SLTNodeArena::new();
        let raw_sel = input(&mut arena, 0, sel_width);
        let zero28 = constant(&mut arena, 0, 28);
        let wide_sel = arena
            .alloc(SLTNode::Concat(vec![(zero28, 28), (raw_sel, 4)]))
            .unwrap();
        let mut root = constant(&mut arena, 0, 16);
        for i in 0u32..8 {
            let lit = constant(&mut arena, i as u64, 32);
            let cmp = arena
                .alloc(SLTNode::Binary(wide_sel, BinaryOp::Eq, lit))
                .unwrap();
            let mask = arena.alloc(SLTNode::Concat(vec![(cmp, 1); 16])).unwrap();
            let val = input(&mut arena, 10 + i, 16);
            let term = arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap();
            root = arena
                .alloc(SLTNode::Binary(root, BinaryOp::Or, term))
                .unwrap();
        }
        reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
        let mut builder = SIRBuilder::new();
        let result =
            SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
        let unit = finish_lowering(builder);
        assert_eq!(
            unit.blocks
                .values()
                .any(|block| matches!(block.terminator, SIRTerminator::Switch { .. })),
            expect_switch
        );
        // For sel_width=8, value 0x13 truncates to 3 in Concat([(zero28, 28), (raw_sel, 4)]),
        // so it must still match i=3.
        let mut memory: crate::HashMap<u32, TestSIRValue> = (0u32..8)
            .map(|i| {
                (
                    10 + i,
                    TestSIRValue {
                        payload: (0x200u16 + i as u16).into(),
                        mask: 0u8.into(),
                    },
                )
            })
            .collect();
        let test_sel = if sel_width == 8 { 0x13u16 } else { 0x3u16 };
        memory.insert(
            0,
            TestSIRValue {
                payload: test_sel.into(),
                mask: 0u8.into(),
            },
        );
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
            0x203u16.into()
        );
    }
}

#[test]
fn one_hot_preserves_multibit_logic_and_guard() {
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 3);
    let wide_guard = input(&mut arena, 1, 4);
    let mut root = constant(&mut arena, 0, 8);
    for i in 1u32..=6 {
        let lit = constant(&mut arena, i as u64, 3);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let pred = arena
            .alloc(SLTNode::Binary(wide_guard, BinaryOp::LogicAnd, cmp))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(pred, 1); 8])).unwrap();
        let val = input(&mut arena, 10 + i, 8);
        let term = arena
            .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, term))
            .unwrap();
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    for g in [0u8, 2, 15] {
        let mut memory: crate::HashMap<u32, TestSIRValue> = (1u32..=6)
            .map(|i| {
                (
                    10 + i,
                    TestSIRValue {
                        payload: (0x10u8 + i as u8).into(),
                        mask: 0u8.into(),
                    },
                )
            })
            .collect();
        memory.insert(
            0,
            TestSIRValue {
                payload: 4u8.into(),
                mask: 0u8.into(),
            },
        );
        memory.insert(
            1,
            TestSIRValue {
                payload: g.into(),
                mask: 0u8.into(),
            },
        );
        let expected = if g != 0 { 0x14u8 } else { 0 };
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
            expected.into()
        );
    }
}

#[test]
fn one_hot_preserves_to_two_state_on_unknown_masked_terms() {
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 3);
    let mut root = constant(&mut arena, 0, 8);
    // Six distinct arms with unknown (X) bits wrapped in `ToTwoState(mask & val)`.
    // Rewriting must preserve `ToTwoState` so unknown bits stay cleared to 0
    // (observable when flowing into `==?` wildcard comparisons).
    for i in 1u32..=6 {
        let lit = constant(&mut arena, i as u64, 3);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(cmp, 1); 8])).unwrap();
        let unknown_val = arena
            .alloc(SLTNode::Constant(
                (i as u8 | 0x80).into(),
                0x80u8.into(),
                8,
                false,
            ))
            .unwrap();
        let masked = arena
            .alloc(SLTNode::Binary(mask, BinaryOp::And, unknown_val))
            .unwrap();
        let term = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, masked))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, term))
            .unwrap();
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    for s in 1u32..=6 {
        let memory = [(
            0,
            TestSIRValue {
                payload: s.into(),
                mask: 0u8.into(),
            },
        )]
        .into_iter()
        .collect();
        let out = &execute_fold_group_sir_with_memory(&unit, &memory)[&result];
        assert_eq!(out.mask, 0u8.into(), "ToTwoState must clear unknown mask");
        assert_eq!(out.payload, s.into());
    }
}

#[test]
fn input_bank_hoists_shared_nested_dynamic_dependencies_once() {
    let mut arena = SLTNodeArena::new();
    let base = input(&mut arena, 0, 16);
    let mut cur = base;
    // Build 3 nested 8-way selector trees where each level's 8 arms are
    // `cur + distinct_const`. Without hoisting shared arm dependencies,
    // lowering would emit 73 Switches and 512 copies of `base`.
    for level in 0u32..3 {
        let sel = input(&mut arena, 1 + level, 3);
        let mut vals: Vec<_> = (0u64..8)
            .map(|c| {
                let k = constant(&mut arena, (level as u64) * 16 + c + 1, 16);
                arena.alloc(SLTNode::Binary(cur, BinaryOp::Add, k)).unwrap()
            })
            .collect();
        for bit in 0..3 {
            let cond = arena
                .alloc(SLTNode::Slice {
                    expr: sel,
                    access: BitAccess::new(bit, bit),
                })
                .unwrap();
            vals = vals
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    arena
                        .alloc(SLTNode::Mux {
                            cond,
                            then_expr: pair[1],
                            else_expr: pair[0],
                        })
                        .unwrap()
                })
                .collect();
        }
        cur = vals[0];
    }

    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, cur, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let base_loads = instruction_count(
        &unit,
        |i| matches!(i, SIRInstruction::Load(_, addr, ..) if *addr == 0),
    );
    let switch_count = unit
        .blocks
        .values()
        .filter(|b| matches!(b.terminator, SIRTerminator::Switch { .. }))
        .count();
    assert_eq!(base_loads, 1, "base load must be hoisted once");
    assert_eq!(
        switch_count, 3,
        "each nested selector level emits one Switch"
    );

    let memory: crate::HashMap<u32, TestSIRValue> = [(0, 100u16), (1, 2), (2, 5), (3, 7)]
        .into_iter()
        .map(|(k, v)| {
            (
                k,
                TestSIRValue {
                    payload: v.into(),
                    mask: 0u8.into(),
                },
            )
        })
        .collect();
    // 100 + (0*16 + 2 + 1) + (1*16 + 5 + 1) + (2*16 + 7 + 1) = 100 + 3 + 22 + 40 = 165
    assert_eq!(
        execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
        165u16.into()
    );
}

#[test]
fn one_hot_1bit_preserves_conjunct_to_two_state_for_wildcard_pattern() {
    let mut arena = SLTNodeArena::new();
    let sel = arena
        .alloc(SLTNode::Input {
            variable: 0u32,
            signed: false,
            index: Vec::new(),
            access: BitAccess::new(0, 2),
        })
        .unwrap();
    let x_lit = arena
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 1, false))
        .unwrap();
    let mut terms = Vec::new();
    for label in 1u8..=6 {
        let lit = arena
            .alloc(SLTNode::Constant(label.into(), 0u8.into(), 3, false))
            .unwrap();
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let inp = arena
            .alloc(SLTNode::Input {
                variable: 10 + u32::from(label),
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let unknown_expr = arena
            .alloc(SLTNode::Binary(inp, BinaryOp::Or, x_lit))
            .unwrap();
        let coerced = arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, unknown_expr))
            .unwrap();
        terms.push(
            arena
                .alloc(SLTNode::Binary(cmp, BinaryOp::And, coerced))
                .unwrap(),
        );
    }
    let mut root = terms[0];
    for &t in &terms[1..] {
        root = arena.alloc(SLTNode::Binary(root, BinaryOp::Or, t)).unwrap();
    }

    crate::decode::reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();

    // Every reconstructed arm must retain its `UnaryOp::ToTwoState` wrapper so
    // unknown bits are cleared before flowing into wildcard comparisons (`==?`).
    let mut stack = vec![(root, false)];
    let mut seen = crate::HashSet::default();
    let mut preserved = 0usize;
    while let Some((node, under_to_two_state)) = stack.pop() {
        if !seen.insert((node, under_to_two_state)) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::ToTwoState, inner) => {
                if matches!(arena.get(*inner), SLTNode::Binary(_, BinaryOp::Or, _)) {
                    preserved += 1;
                }
                stack.push((*inner, true));
            }
            SLTNode::Constant(_, mask, ..) if !mask.is_zero() => {
                assert!(
                    under_to_two_state,
                    "unknown literal escaped ToTwoState conversion in rewritten one-hot tree"
                );
            }
            other => {
                for child in crate::canon::operands(other) {
                    stack.push((child, under_to_two_state));
                }
            }
        }
    }
    assert_eq!(
        preserved, 6,
        "all 6 conjunct ToTwoState wrappers must be preserved"
    );
}

#[test]
fn replicated_mask_and_around_one_hot_mux_lowers_to_guarded_switch() {
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 4);
    let enable = input(&mut arena, 1, 1);
    let mut terms = Vec::new();
    for label in 1u64..=10 {
        let lit = constant(&mut arena, label, 4);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(cmp, 1); 2])).unwrap();
        let val = input(&mut arena, 10 + label as u32, 2);
        terms.push(
            arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap(),
        );
    }
    let mut inner = terms[0];
    for &t in &terms[1..] {
        inner = arena
            .alloc(SLTNode::Binary(inner, BinaryOp::Or, t))
            .unwrap();
    }
    let outer_mask = arena.alloc(SLTNode::Concat(vec![(enable, 1); 2])).unwrap();
    let mut root = arena
        .alloc(SLTNode::Binary(outer_mask, BinaryOp::And, inner))
        .unwrap();

    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert!(
        matches!(arena.get(root), SLTNode::Mux { cond, .. } if *cond == enable),
        "outer replicated-mask AND must become a Mux guarded by enable"
    );

    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let entry = &unit.blocks[&unit.entry_block_id];
    assert!(
        matches!(entry.terminator, SIRTerminator::Branch { .. }),
        "outer guard must branch before entering the Switch"
    );
    assert!(
        unit.blocks
            .values()
            .any(|b| matches!(b.terminator, SIRTerminator::Switch { .. })),
        "inner one-hot decode must still lower to a Switch"
    );

    for en in 0..=1u64 {
        for s in 0..16u64 {
            let mut memory: crate::HashMap<u32, TestSIRValue> = [(0, s), (1, en)]
                .into_iter()
                .chain((1u64..=10).map(|lbl| (10 + lbl as u32, (lbl % 3) + 1)))
                .map(|(k, v)| {
                    (
                        k,
                        TestSIRValue {
                            payload: v.into(),
                            mask: 0u8.into(),
                        },
                    )
                })
                .collect();
            let expected = if en == 1 && (1..=10).contains(&s) {
                (s % 3) + 1
            } else {
                0
            };
            assert_eq!(
                execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
                BigUint::from(expected),
                "en={en}, sel={s}"
            );
            memory.clear();
        }
    }
}

#[test]
fn replicated_mask_and_rejects_unknown_guard_and_z_data() {
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 4);
    let lhs_wild = input(&mut arena, 1, 4);
    let rhs_wild = input(&mut arena, 2, 4);
    let unknown_guard = arena
        .alloc(SLTNode::Binary(lhs_wild, BinaryOp::EqWildcard, rhs_wild))
        .unwrap();
    let mut terms = Vec::new();
    for label in 1u64..=8 {
        let lit = constant(&mut arena, label, 4);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(cmp, 1); 2])).unwrap();
        let val = input(&mut arena, 10 + label as u32, 2);
        terms.push(
            arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap(),
        );
    }
    let mut inner = terms[0];
    for &t in &terms[1..] {
        inner = arena
            .alloc(SLTNode::Binary(inner, BinaryOp::Or, t))
            .unwrap();
    }
    let outer_mask = arena
        .alloc(SLTNode::Concat(vec![(unknown_guard, 1); 2]))
        .unwrap();
    let mut root = arena
        .alloc(SLTNode::Binary(outer_mask, BinaryOp::And, inner))
        .unwrap();

    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert!(
        matches!(arena.get(root), SLTNode::Binary(_, BinaryOp::And, _)),
        "unknown guard must keep the bitwise AND instead of turning into a Mux"
    );

    // Also verify a decoded mux containing a Z literal is not rewritten to Mux
    // (1'b1 & 1'bz === 1'bx, whereas 1'b1 ? 1'bz : 1'b0 === 1'bz).
    let mut z_arena = SLTNodeArena::new();
    let z_sel = input(&mut z_arena, 0, 4);
    let z_en = input(&mut z_arena, 1, 1);
    let z_lit = z_arena
        .alloc(SLTNode::Constant(0u8.into(), 3u8.into(), 2, false))
        .unwrap();
    let mut z_terms = Vec::new();
    for label in 1u64..=8 {
        let lit = constant(&mut z_arena, label, 4);
        let cmp = z_arena
            .alloc(SLTNode::Binary(z_sel, BinaryOp::Eq, lit))
            .unwrap();
        let mask = z_arena.alloc(SLTNode::Concat(vec![(cmp, 1); 2])).unwrap();
        let val = if label == 1 {
            z_lit
        } else {
            input(&mut z_arena, 10 + label as u32, 2)
        };
        z_terms.push(
            z_arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap(),
        );
    }
    let mut z_inner = z_terms[0];
    for &t in &z_terms[1..] {
        z_inner = z_arena
            .alloc(SLTNode::Binary(z_inner, BinaryOp::Or, t))
            .unwrap();
    }
    let z_outer_mask = z_arena.alloc(SLTNode::Concat(vec![(z_en, 1); 2])).unwrap();
    let mut z_root = z_arena
        .alloc(SLTNode::Binary(z_outer_mask, BinaryOp::And, z_inner))
        .unwrap();
    reduce_two_state_decodes(&mut z_arena, [&mut z_root]).unwrap();
    assert!(
        matches!(z_arena.get(z_root), SLTNode::Binary(_, BinaryOp::And, _)),
        "decoded mux with unknown literal must keep the bitwise AND"
    );

    // `UnaryOp::FromPlanes` can synthesize Z bits from an entirely two-state
    // operand, so a decoded priority chain with a `FromPlanes` default must
    // also keep the bitwise AND.
    let mut fp_arena = SLTNodeArena::new();
    let fp_sel = input(&mut fp_arena, 0, 4);
    let fp_en = input(&mut fp_arena, 1, 1);
    let fp_planes = input(&mut fp_arena, 2, 128);
    let fp_default = fp_arena
        .alloc(SLTNode::Unary(UnaryOp::FromPlanes, fp_planes))
        .unwrap();
    let mut fp_chain = fp_default;
    for label in (1u64..=8).rev() {
        let lit = constant(&mut fp_arena, label, 4);
        let cond = fp_arena
            .alloc(SLTNode::Binary(fp_sel, BinaryOp::Eq, lit))
            .unwrap();
        let val = input(&mut fp_arena, 10 + label as u32, 64);
        fp_chain = fp_arena
            .alloc(SLTNode::Mux {
                cond,
                then_expr: val,
                else_expr: fp_chain,
            })
            .unwrap();
    }
    let fp_mask = fp_arena
        .alloc(SLTNode::Concat(vec![(fp_en, 1); 64]))
        .unwrap();
    let mut fp_root = fp_arena
        .alloc(SLTNode::Binary(fp_mask, BinaryOp::And, fp_chain))
        .unwrap();
    reduce_two_state_decodes(&mut fp_arena, [&mut fp_root]).unwrap();
    assert!(
        matches!(fp_arena.get(fp_root), SLTNode::Binary(_, BinaryOp::And, _)),
        "decoded mux containing FromPlanes must keep the bitwise AND"
    );
}

#[test]
fn decision_compacts_mixed_slice_disjunction_preserving_residual_terms() {
    let mut arena = SLTNodeArena::new();
    let word = input(&mut arena, 0, 32);
    let sel = arena
        .alloc(SLTNode::Slice {
            expr: word,
            access: BitAccess::new(0, 11),
        })
        .unwrap();
    let extra = input(&mut arena, 1, 1);
    // 10 exact CSR addresses across 2 64-entry pages plus 1 residual predicate.
    let labels = [
        0x300u64, 0x301, 0x304, 0x305, 0x320, 0x340, 0x341, 0x342, 0x343, 0x344,
    ];
    let mut root = extra;
    for &lbl in &labels {
        let lit = constant(&mut arena, lbl, 12);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, cmp))
            .unwrap();
    }
    let before_eq = arena
        .iter()
        .filter(|n| matches!(n, SLTNode::Binary(_, BinaryOp::Eq, _)))
        .count();
    assert_eq!(before_eq, labels.len());

    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();

    // Lower and verify exact truth table for every matching label, nearby misses,
    // and both values of `extra`.
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(false).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let eq_insts = instruction_count(&unit, |i| {
        matches!(i, SIRInstruction::Binary(_, _, BinaryOp::Eq, _))
    });
    assert!(
        eq_insts < labels.len(),
        "expected mixed slice disjunction to compact comparisons, got {eq_insts}"
    );
    for ex in [0u64, 1] {
        for addr in [
            0x000u64, 0x2ff, 0x300, 0x301, 0x302, 0x304, 0x305, 0x320, 0x33f, 0x340, 0x341, 0x342,
            0x343, 0x344, 0x345, 0x7ff, 0xfff,
        ] {
            let full_word = (0xabcd_0000u64) | addr;
            let memory: crate::HashMap<u32, TestSIRValue> = [(0, full_word), (1, ex)]
                .into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        TestSIRValue {
                            payload: v.into(),
                            mask: 0u8.into(),
                        },
                    )
                })
                .collect();
            let expected = u64::from(ex == 1 || labels.contains(&addr));
            assert_eq!(
                execute_fold_group_sir_with_memory(&unit, &memory)[&result].payload,
                BigUint::from(expected),
                "extra={ex}, addr={addr:#x}"
            );
        }
    }
}

#[test]
fn factor_common_guard_wraps_wide_masked_or_through_mux_concat_slices() {
    let mut arena = SLTNodeArena::new();
    let gate = input(&mut arena, 0, 1);
    let cond = input(&mut arena, 1, 1);
    let a = input(&mut arena, 2, 32);
    let b = input(&mut arena, 3, 32);
    // Build 6 wide masked-OR terms without a single 6-way selector, where 2
    // terms receive `gate` through `Slice(Mux(cond, Concat(gate & ...), Concat(gate & ...)))`
    // (mirroring bitmanip cofactored min/max + datapath muxes).
    let mut terms = Vec::new();
    for i in 0u32..4 {
        let sel = input(&mut arena, 10 + i, 1);
        let pred = arena
            .alloc(SLTNode::Binary(gate, BinaryOp::And, sel))
            .unwrap();
        let mask = arena.alloc(SLTNode::Concat(vec![(pred, 1); 32])).unwrap();
        let mut val = arena.alloc(SLTNode::Binary(a, BinaryOp::Add, b)).unwrap();
        for k in 1u64..=10 {
            let c = constant(&mut arena, k + u64::from(i) * 16, 32);
            val = arena.alloc(SLTNode::Binary(val, BinaryOp::Xor, c)).unwrap();
        }
        terms.push(
            arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap(),
        );
    }
    let s4 = input(&mut arena, 20, 1);
    let s5 = input(&mut arena, 21, 1);
    let g_then_hi = arena
        .alloc(SLTNode::Binary(gate, BinaryOp::And, s4))
        .unwrap();
    let g_then_lo = arena
        .alloc(SLTNode::Binary(gate, BinaryOp::And, s5))
        .unwrap();
    let g_else_hi = arena
        .alloc(SLTNode::Binary(gate, BinaryOp::And, s5))
        .unwrap();
    let g_else_lo = arena
        .alloc(SLTNode::Binary(gate, BinaryOp::And, s4))
        .unwrap();
    let pair_then = arena
        .alloc(SLTNode::Concat(vec![(g_then_hi, 1), (g_then_lo, 1)]))
        .unwrap();
    let pair_else = arena
        .alloc(SLTNode::Concat(vec![(g_else_hi, 1), (g_else_lo, 1)]))
        .unwrap();
    let pair_mux = arena
        .alloc(SLTNode::Mux {
            cond,
            then_expr: pair_then,
            else_expr: pair_else,
        })
        .unwrap();
    for (bit, val) in [(1usize, a), (0usize, b)] {
        let bit_sel = arena
            .alloc(SLTNode::Slice {
                expr: pair_mux,
                access: BitAccess::new(bit, bit),
            })
            .unwrap();
        let mask = arena
            .alloc(SLTNode::Concat(vec![(bit_sel, 1); 32]))
            .unwrap();
        terms.push(
            arena
                .alloc(SLTNode::Binary(mask, BinaryOp::And, val))
                .unwrap(),
        );
    }
    let mut root = terms[0];
    for &t in &terms[1..] {
        root = arena.alloc(SLTNode::Binary(root, BinaryOp::Or, t)).unwrap();
    }

    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    assert!(
        matches!(arena.get(root), SLTNode::Mux { cond, .. } if *cond == gate),
        "expected wide masked-OR tree to be wrapped in Mux(gate, ..., 0)"
    );
}

#[test]
fn decision_preserves_to_two_state_on_unknown_residual_and_handles_shared_or_dags() {
    // 1. Mixed disjunction containing `ToTwoState(1'bx)` must keep `ToTwoState`
    //    so unknown bits never leak when the selector misses all labels.
    let mut arena = SLTNodeArena::new();
    let sel = input(&mut arena, 0, 4);
    let x_lit = arena
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 1, false))
        .unwrap();
    let coerced = arena
        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, x_lit))
        .unwrap();
    let mut root = coerced;
    for lbl in 0u64..8 {
        let lit = constant(&mut arena, lbl, 4);
        let cmp = arena
            .alloc(SLTNode::Binary(sel, BinaryOp::Eq, lit))
            .unwrap();
        root = arena
            .alloc(SLTNode::Binary(root, BinaryOp::Or, cmp))
            .unwrap();
    }
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let mut builder = SIRBuilder::new();
    let result =
        SLTToSIRLowerer::new(true).lower(&mut builder, root, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    let memory: crate::HashMap<u32, TestSIRValue> = [(
        0,
        TestSIRValue {
            payload: 15u8.into(),
            mask: 0u8.into(),
        },
    )]
    .into_iter()
    .collect();
    let out = &execute_fold_group_sir_with_memory(&unit, &memory)[&result];
    assert_eq!(out.mask, 0u8.into(), "ToTwoState must remain on residual X");
    assert_eq!(out.payload, 0u8.into());

    // 2. Shared OR DAG `p_{k+1} = p_k | p_k` built atop a compacted 8-label
    //    disjunction must stay linear rather than expanding exponentially.
    let mut dag_arena = SLTNodeArena::new();
    let dsel = input(&mut dag_arena, 0, 4);
    let c0 = constant(&mut dag_arena, 0, 4);
    let mut p = dag_arena
        .alloc(SLTNode::Binary(dsel, BinaryOp::Eq, c0))
        .unwrap();
    for lbl in 1u64..8 {
        let lit = constant(&mut dag_arena, lbl, 4);
        let cmp = dag_arena
            .alloc(SLTNode::Binary(dsel, BinaryOp::Eq, lit))
            .unwrap();
        p = dag_arena
            .alloc(SLTNode::Binary(p, BinaryOp::Or, cmp))
            .unwrap();
    }
    for _ in 0..32 {
        p = dag_arena
            .alloc(SLTNode::Binary(p, BinaryOp::Or, p))
            .unwrap();
    }
    let nodes_before = dag_arena.len();
    reduce_two_state_decodes(&mut dag_arena, [&mut p]).unwrap();
    assert!(
        dag_arena.len() < nodes_before + 256,
        "shared OR DAG must stay linear, grew from {nodes_before} to {}",
        dag_arena.len()
    );
}

#[test]
fn reduce_two_state_decodes_coalesces_contiguous_slice_equalities() {
    // 1. Reduction-AND over 8 contiguous 4-bit nibble equalities on shifted
    //    slices (`a[45:14] == b[31:0]`) coalesces into a single 32-bit `Eq`.
    let mut arena = SLTNodeArena::new();
    let a_wide = input(&mut arena, 0, 64);
    let b_wide = input(&mut arena, 1, 32);
    let mut parts = Vec::new();
    for part in (0..8).rev() {
        let sa = arena
            .alloc(SLTNode::Slice {
                expr: a_wide,
                access: BitAccess::new(14 + part * 4, 14 + part * 4 + 3),
            })
            .unwrap();
        let sb = arena
            .alloc(SLTNode::Slice {
                expr: b_wide,
                access: BitAccess::new(part * 4, part * 4 + 3),
            })
            .unwrap();
        let eq = arena.alloc(SLTNode::Binary(sa, BinaryOp::Eq, sb)).unwrap();
        parts.push((eq, 1));
    }
    let cat = arena.alloc(SLTNode::Concat(parts)).unwrap();
    let mut root = arena.alloc(SLTNode::Unary(UnaryOp::And, cat)).unwrap();
    reduce_two_state_decodes(&mut arena, [&mut root]).unwrap();
    let SLTNode::Binary(lhs, BinaryOp::Eq, rhs) = *arena.get(root) else {
        panic!("expected single wide Eq, got {:?}", arena.get(root));
    };
    assert_eq!(arena.node_width(lhs), Some(32));
    assert_eq!(arena.node_width(rhs), Some(32));

    // 2. Bitwise/logical AND tree with residual predicate and commuted operands
    //    coalesces the adjacent equalities while preserving the residual.
    let mut arena2 = SLTNodeArena::new();
    let valid = input(&mut arena2, 10, 1);
    let a0 = arena2
        .alloc(SLTNode::Input {
            variable: 11,
            signed: false,
            index: vec![],
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let b0 = arena2
        .alloc(SLTNode::Input {
            variable: 12,
            signed: false,
            index: vec![],
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let a1 = arena2
        .alloc(SLTNode::Input {
            variable: 11,
            signed: false,
            index: vec![],
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let b1 = arena2
        .alloc(SLTNode::Input {
            variable: 12,
            signed: false,
            index: vec![],
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let eq0 = arena2.alloc(SLTNode::Binary(a0, BinaryOp::Eq, b0)).unwrap();
    let eq1 = arena2.alloc(SLTNode::Binary(b1, BinaryOp::Eq, a1)).unwrap();
    let pair = arena2
        .alloc(SLTNode::Binary(valid, BinaryOp::LogicAnd, eq0))
        .unwrap();
    let mut root2 = arena2
        .alloc(SLTNode::Binary(pair, BinaryOp::And, eq1))
        .unwrap();
    reduce_two_state_decodes(&mut arena2, [&mut root2]).unwrap();
    let SLTNode::Binary(l2, BinaryOp::And, r2) = *arena2.get(root2) else {
        panic!("expected residual AND wide Eq, got {:?}", arena2.get(root2));
    };
    assert_eq!(l2, valid);
    let SLTNode::Binary(eq_l, BinaryOp::Eq, eq_r) = *arena2.get(r2) else {
        panic!("expected coalesced 8-bit Eq, got {:?}", arena2.get(r2));
    };
    assert_eq!(arena2.node_width(eq_l), Some(8));
    assert_eq!(arena2.node_width(eq_r), Some(8));

    // 3. Adjacent constant slice comparisons merge into one wide constant
    //    comparison, and contradictory overlapping comparisons fold to 0.
    let mut arena3 = SLTNodeArena::new();
    let op = input(&mut arena3, 20, 8);
    let lo = arena3
        .alloc(SLTNode::Slice {
            expr: op,
            access: BitAccess::new(0, 1),
        })
        .unwrap();
    let hi = arena3
        .alloc(SLTNode::Slice {
            expr: op,
            access: BitAccess::new(2, 6),
        })
        .unwrap();
    let c_lo = constant(&mut arena3, 0b11, 2);
    let c_hi = constant(&mut arena3, 0b01100, 5);
    let e_lo = arena3
        .alloc(SLTNode::Binary(lo, BinaryOp::Eq, c_lo))
        .unwrap();
    let e_hi = arena3
        .alloc(SLTNode::Binary(hi, BinaryOp::Eq, c_hi))
        .unwrap();
    let mut root3 = arena3
        .alloc(SLTNode::Binary(e_lo, BinaryOp::And, e_hi))
        .unwrap();
    reduce_two_state_decodes(&mut arena3, [&mut root3]).unwrap();
    let SLTNode::Binary(cl, BinaryOp::Eq, cr) = *arena3.get(root3) else {
        panic!("expected merged constant Eq, got {:?}", arena3.get(root3));
    };
    assert_eq!(arena3.node_width(cl), Some(7));
    assert_eq!(
        arena3.get(cr),
        &SLTNode::Constant(0b0110011u8.into(), 0u8.into(), 7, false)
    );

    let bad_c = constant(&mut arena3, 0b00, 2);
    let bad_eq = arena3
        .alloc(SLTNode::Binary(lo, BinaryOp::Eq, bad_c))
        .unwrap();
    let mut contra = arena3
        .alloc(SLTNode::Binary(e_lo, BinaryOp::And, bad_eq))
        .unwrap();
    reduce_two_state_decodes(&mut arena3, [&mut contra]).unwrap();
    assert_eq!(
        arena3.get(contra),
        &SLTNode::Constant(0u8.into(), 0u8.into(), 1, false)
    );

    // 4. Four-state unknown operand must not be coalesced (preserves `0 & X = 0`).
    let mut arena4 = SLTNodeArena::new();
    let x_hi = arena4
        .alloc(SLTNode::Constant(0u8.into(), 0xfu8.into(), 4, false))
        .unwrap();
    let z4 = constant(&mut arena4, 0, 4);
    let o4 = constant(&mut arena4, 1, 4);
    let v = input(&mut arena4, 30, 8);
    let v_lo = arena4
        .alloc(SLTNode::Slice {
            expr: v,
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let v_hi = arena4
        .alloc(SLTNode::Slice {
            expr: v,
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let eq_lo = arena4
        .alloc(SLTNode::Binary(v_lo, BinaryOp::Eq, o4))
        .unwrap();
    let eq_hi = arena4
        .alloc(SLTNode::Binary(v_hi, BinaryOp::Eq, x_hi))
        .unwrap();
    let cat4 = arena4
        .alloc(SLTNode::Concat(vec![(eq_hi, 1), (eq_lo, 1)]))
        .unwrap();
    let mut root4 = arena4.alloc(SLTNode::Unary(UnaryOp::And, cat4)).unwrap();
    let orig_root4 = root4;
    let _ = z4;
    reduce_two_state_decodes(&mut arena4, [&mut root4]).unwrap();
    assert_eq!(root4, orig_root4);

    // 5. Shared equality leaf (used by another root) must not be duplicated.
    let mut arena5 = SLTNodeArena::new();
    let x = input(&mut arena5, 40, 8);
    let x_lo = arena5
        .alloc(SLTNode::Slice {
            expr: x,
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let x_hi = arena5
        .alloc(SLTNode::Slice {
            expr: x,
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let c5 = constant(&mut arena5, 5, 4);
    let c6 = constant(&mut arena5, 6, 4);
    let shared_lo = arena5
        .alloc(SLTNode::Binary(x_lo, BinaryOp::Eq, c5))
        .unwrap();
    let priv_hi = arena5
        .alloc(SLTNode::Binary(x_hi, BinaryOp::Eq, c6))
        .unwrap();
    let mut shared_and = arena5
        .alloc(SLTNode::Binary(shared_lo, BinaryOp::And, priv_hi))
        .unwrap();
    let mut other_root = shared_lo;
    let orig_shared_and = shared_and;
    reduce_two_state_decodes(&mut arena5, [&mut shared_and, &mut other_root]).unwrap();
    assert_eq!(shared_and, orig_shared_and);

    // 6. Concat part whose declared width truncates a wider nested concat must
    //    NOT be flattened/coalesced.
    let mut arena6 = SLTNodeArena::new();
    let w = input(&mut arena6, 50, 12);
    let s0 = arena6
        .alloc(SLTNode::Slice {
            expr: w,
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let s1 = arena6
        .alloc(SLTNode::Slice {
            expr: w,
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let s2 = arena6
        .alloc(SLTNode::Slice {
            expr: w,
            access: BitAccess::new(8, 11),
        })
        .unwrap();
    let c0 = constant(&mut arena6, 0x1, 4);
    let c1 = constant(&mut arena6, 0x2, 4);
    let c2 = constant(&mut arena6, 0x3, 4);
    let q0 = arena6.alloc(SLTNode::Binary(s0, BinaryOp::Eq, c0)).unwrap();
    let q1 = arena6.alloc(SLTNode::Binary(s1, BinaryOp::Eq, c1)).unwrap();
    let q2 = arena6.alloc(SLTNode::Binary(s2, BinaryOp::Eq, c2)).unwrap();
    let inner3 = arena6
        .alloc(SLTNode::Concat(vec![(q2, 1), (q1, 1), (q0, 1)]))
        .unwrap();
    // Truncates inner3 (width 3) to width 2, discarding q2.
    let outer = arena6
        .alloc(SLTNode::Concat(vec![(inner3, 2), (q0, 1)]))
        .unwrap();
    let mut root6 = arena6.alloc(SLTNode::Unary(UnaryOp::And, outer)).unwrap();
    let orig_root6 = root6;
    reduce_two_state_decodes(&mut arena6, [&mut root6]).unwrap();
    assert_eq!(root6, orig_root6);

    // 7. Deep left-associated 1-bit AND chain must stay iterative and bounded.
    let mut arena7 = SLTNodeArena::new();
    let bit = input(&mut arena7, 60, 1);
    let mut deep = bit;
    for i in 1u32..=5000 {
        let leaf = input(&mut arena7, 60 + i, 1);
        deep = arena7
            .alloc(SLTNode::Binary(deep, BinaryOp::And, leaf))
            .unwrap();
    }
    let orig_deep = deep;
    reduce_two_state_decodes(&mut arena7, [&mut deep]).unwrap();
    assert_eq!(deep, orig_deep);
}

#[test]
fn reduce_two_state_decodes_folds_four_bit_lut_popcount_and_preserves_unknowns() {
    // 1. Padded 4-state sentinel LUT `{1'bx, 16'h7ee8, 1'bx} >> (1 + zext(n))`
    //    matches `UnaryOp::PopCount(n)` on all 16 inputs.
    let mut arena = SLTNodeArena::new();
    let word = input(&mut arena, 0, 8);
    let nib0 = arena
        .alloc(SLTNode::Slice {
            expr: word,
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let nib1 = arena
        .alloc(SLTNode::Slice {
            expr: word,
            access: BitAccess::new(4, 7),
        })
        .unwrap();
    let x1 = arena
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 1, false))
        .unwrap();
    let lut16 = constant(&mut arena, 0x7ee8, 16);
    let padded_lut = arena
        .alloc(SLTNode::Concat(vec![(x1, 1), (lut16, 16), (x1, 1)]))
        .unwrap();
    let z60 = constant(&mut arena, 0, 60);
    let one64 = constant(&mut arena, 1, 64);

    let make_pop4 = |arena: &mut SLTNodeArena<u32>, nib: NodeId, direct: bool| {
        let b2 = arena.alloc(SLTNode::Unary(UnaryOp::And, nib)).unwrap();
        let b0 = arena.alloc(SLTNode::Unary(UnaryOp::Xor, nib)).unwrap();
        let shifted = if direct {
            arena
                .alloc(SLTNode::Binary(lut16, BinaryOp::Shr, nib))
                .unwrap()
        } else {
            let zext = arena
                .alloc(SLTNode::Concat(vec![(z60, 60), (nib, 4)]))
                .unwrap();
            let idx = arena
                .alloc(SLTNode::Binary(one64, BinaryOp::Add, zext))
                .unwrap();
            arena
                .alloc(SLTNode::Binary(padded_lut, BinaryOp::Shr, idx))
                .unwrap()
        };
        let b1 = arena
            .alloc(SLTNode::Slice {
                expr: shifted,
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        arena
            .alloc(SLTNode::Concat(vec![(b2, 1), (b1, 1), (b0, 1)]))
            .unwrap()
    };

    let mut pop0 = make_pop4(&mut arena, nib0, false);
    let mut pop1 = make_pop4(&mut arena, nib1, true);
    reduce_two_state_decodes(&mut arena, [&mut pop0, &mut pop1]).unwrap();
    assert_eq!(arena.get(pop0), &SLTNode::Unary(UnaryOp::PopCount, nib0));
    assert_eq!(arena.get(pop1), &SLTNode::Unary(UnaryOp::PopCount, nib1));

    // Verify all 16 nibble values lower and execute to exact popcount.
    let mut builder = SIRBuilder::new();
    let r0 = SLTToSIRLowerer::new(false).lower(&mut builder, pop0, &arena, &mut Default::default());
    let unit = finish_lowering(builder);
    for n in 0u64..16 {
        let memory: crate::HashMap<u32, TestSIRValue> = [(
            0,
            TestSIRValue {
                payload: n.into(),
                mask: 0u8.into(),
            },
        )]
        .into_iter()
        .collect();
        assert_eq!(
            execute_fold_group_sir_with_memory(&unit, &memory)[&r0].payload,
            BigUint::from(n.count_ones()),
            "n={n:#x}"
        );
    }

    // 2. Nibble containing X must NOT fold (4-state unknowns must survive).
    let mut arena2 = SLTNodeArena::new();
    let lo3 = input(&mut arena2, 1, 3);
    let unk1 = arena2
        .alloc(SLTNode::Constant(0u8.into(), 1u8.into(), 1, false))
        .unwrap();
    let unk_nib = arena2
        .alloc(SLTNode::Concat(vec![(unk1, 1), (lo3, 3)]))
        .unwrap();
    let lut = constant(&mut arena2, 0x7ee8, 16);
    let b2 = arena2.alloc(SLTNode::Unary(UnaryOp::And, unk_nib)).unwrap();
    let b0 = arena2.alloc(SLTNode::Unary(UnaryOp::Xor, unk_nib)).unwrap();
    let sh = arena2
        .alloc(SLTNode::Binary(lut, BinaryOp::Shr, unk_nib))
        .unwrap();
    let b1 = arena2
        .alloc(SLTNode::Slice {
            expr: sh,
            access: BitAccess::new(0, 0),
        })
        .unwrap();
    let mut unk_root = arena2
        .alloc(SLTNode::Concat(vec![(b2, 1), (b1, 1), (b0, 1)]))
        .unwrap();
    let orig_unk = unk_root;
    reduce_two_state_decodes(&mut arena2, [&mut unk_root]).unwrap();
    assert_eq!(unk_root, orig_unk);

    // 3. Wrong LUT constant (off by 1 bit) must NOT fold.
    let mut arena3 = SLTNodeArena::new();
    let n3 = input(&mut arena3, 2, 4);
    let bad_lut = constant(&mut arena3, 0x7ee9, 16);
    let b2 = arena3.alloc(SLTNode::Unary(UnaryOp::And, n3)).unwrap();
    let b0 = arena3.alloc(SLTNode::Unary(UnaryOp::Xor, n3)).unwrap();
    let sh = arena3
        .alloc(SLTNode::Binary(bad_lut, BinaryOp::Shr, n3))
        .unwrap();
    let b1 = arena3
        .alloc(SLTNode::Slice {
            expr: sh,
            access: BitAccess::new(0, 0),
        })
        .unwrap();
    let mut bad_root = arena3
        .alloc(SLTNode::Concat(vec![(b2, 1), (b1, 1), (b0, 1)]))
        .unwrap();
    let orig_bad = bad_root;
    reduce_two_state_decodes(&mut arena3, [&mut bad_root]).unwrap();
    assert_eq!(bad_root, orig_bad);

    // 4. Signed 4-bit nibble compared against wider signed `32'sd15` sign-extends
    //    `4'hf` to `-1 != 15`, so it must NOT be treated as `&nibble`.
    let mut arena4 = SLTNodeArena::new();
    let snib = arena4
        .alloc(SLTNode::Input {
            variable: 3,
            signed: true,
            index: vec![],
            access: BitAccess::new(0, 3),
        })
        .unwrap();
    let wide_s15 = arena4
        .alloc(SLTNode::Constant(15u8.into(), 0u8.into(), 32, true))
        .unwrap();
    let lut4 = constant(&mut arena4, 0x7ee8, 16);
    let b2 = arena4
        .alloc(SLTNode::Binary(snib, BinaryOp::Eq, wide_s15))
        .unwrap();
    let b0 = arena4.alloc(SLTNode::Unary(UnaryOp::Xor, snib)).unwrap();
    let sh = arena4
        .alloc(SLTNode::Binary(lut4, BinaryOp::Shr, snib))
        .unwrap();
    let b1 = arena4
        .alloc(SLTNode::Slice {
            expr: sh,
            access: BitAccess::new(0, 0),
        })
        .unwrap();
    let mut signed_root = arena4
        .alloc(SLTNode::Concat(vec![(b2, 1), (b1, 1), (b0, 1)]))
        .unwrap();
    let orig_signed = signed_root;
    reduce_two_state_decodes(&mut arena4, [&mut signed_root]).unwrap();
    assert_eq!(signed_root, orig_signed);
}
