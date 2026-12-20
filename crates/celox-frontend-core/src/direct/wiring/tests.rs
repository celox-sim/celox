use super::*;
use crate::{SourceVarId, VariableKind};
use celox_design::{DomainKind, PortTypeKind, VariableMetadata};

fn plan(widths: &[usize], comb: Vec<Stmt>) -> Plan {
    Plan {
        variables: widths
            .iter()
            .enumerate()
            .map(|(i, &width)| VariableInfo {
                id: SourceVarId(i as u32),
                path: Vec::new(),
                var_kind: VariableKind::Variable,
                signed: false,
                metadata: VariableMetadata {
                    width,
                    is_4state: true,
                    kind: DomainKind::Other,
                    type_kind: PortTypeKind::Logic,
                    array_dims: Vec::new(),
                    value_kind: Default::default(),
                },
                packed_dims: Vec::new(),
                packed_ranges: Vec::new(),
                unpacked_ranges: Vec::new(),
            })
            .collect(),
        comb,
        ..Default::default()
    }
}

fn expr(width: usize, op: Op) -> Expr {
    Expr {
        width,
        signed: false,
        op,
    }
}

fn bit(i: usize) -> Expr {
    expr(1, Op::Read(i))
}

fn field(i: usize, width: usize, offset: usize) -> Expr {
    expr(1, Op::Select(Box::new(expr(width, Op::Read(i))), offset))
}

fn store(i: usize, offset: usize, value: Expr) -> Stmt {
    Stmt::Store(
        i,
        expr(64, Op::Const(offset.into(), BigUint::default())),
        value.width,
        value,
    )
}

#[test]
fn topological_order_reuses_the_driver_buffer_across_permutation_cycles() {
    // Reordering this chain visits cycles of lengths one, two and three.
    let drivers = [4, 7, 3, 5, 1, 6, 2, 8].map(|i| Stmt::Assign(i, bit(i - 1)));
    let design = plan(&[1; 9], Vec::from(drivers));
    let buffer = design.comb.as_ptr();
    let ordered = design.try_schedule().unwrap();
    assert_eq!(ordered.comb.len(), 8);
    for (index, stmt) in ordered.comb.iter().enumerate() {
        let Stmt::Assign(
            dst,
            Expr {
                op: Op::Read(src), ..
            },
        ) = stmt
        else {
            panic!()
        };
        assert_eq!((*dst, *src), (index + 1, index));
    }
    assert_eq!(ordered.comb.as_ptr(), buffer);
}

#[test]
fn interleaved_partial_drivers_compact_at_the_first_store_in_place() {
    let mut design = plan(
        &[1, 1, 3, 2, 1, 1],
        vec![
            store(2, 2, bit(0)),
            store(2, 0, bit(1)),
            Stmt::Assign(4, bit(0)),
            store(3, 0, bit(1)),
            store(2, 1, bit(0)),
            Stmt::Assign(5, bit(1)),
            Stmt::Call(vec![store(3, 1, bit(0))]),
        ],
    );
    let buffer = design.comb.as_ptr();
    design.collect_parts(false).unwrap();
    let [
        Stmt::Parallel(first),
        Stmt::Assign(4, _),
        Stmt::Block(second),
        Stmt::Assign(5, _),
    ] = design.comb.as_slice()
    else {
        panic!("unexpected driver order")
    };
    assert_eq!(first.len(), 3);
    for (stmt, expected) in first.iter().zip([2, 0, 1]) {
        let Stmt::Store(2, pos, 1, _) = stmt else {
            panic!()
        };
        assert_eq!(pos.store_range(1), Some((expected, 1)));
    }
    assert!(matches!(
        second.as_slice(),
        [Stmt::Store(3, ..), Stmt::Call(_)]
    ));
    assert_eq!(design.comb.as_ptr(), buffer);
}

#[test]
fn feedback_follows_a_field_through_a_port_and_concat() {
    let design = plan(
        &[1, 1, 3, 3, 1],
        vec![
            Stmt::Assign(4, field(3, 3, 2)),
            Stmt::Assign(3, expr(3, Op::Read(2))),
            store(2, 1, expr(2, Op::Concat(vec![bit(0), bit(1)]))),
            store(2, 0, bit(4)),
        ],
    )
    .schedule()
    .unwrap();
    assert!(matches!(
        design.comb[0],
        Stmt::Assign(
            4,
            Expr {
                op: Op::Read(0),
                ..
            }
        )
    ));
    assert_eq!(design.comb.len(), 3);
}

#[test]
fn feedback_rewrites_leave_downstream_partial_outputs_parallel() {
    let mut design = plan(
        &[1, 1, 3, 3, 1, 3],
        vec![
            Stmt::Assign(4, field(3, 3, 2)),
            Stmt::Assign(3, expr(3, Op::Read(2))),
            store(2, 1, expr(2, Op::Concat(vec![bit(0), bit(1)]))),
            store(2, 0, bit(4)),
            store(5, 1, bit(4)),
            store(5, 2, field(3, 3, 1)),
        ],
    );
    assert!(design.clone().schedule().is_none());
    design.allow_undriven_parts = true;
    let design = design.schedule().unwrap();
    assert!(
        design
            .comb
            .iter()
            .any(|stmt| matches!(stmt, Stmt::Parallel(parts)
        if matches!(&parts[..], [Stmt::Store(5,..), Stmt::Store(5,..)])))
    );
}

#[test]
fn ordered_prefix_stores_keep_their_continuous_driver_coverage() {
    for (first, second) in [(0, 2), (2, 0)] {
        let stores = vec![
            store(
                1,
                first,
                expr(1, Op::Unary(UnaryOp::BitNot, Box::new(bit(0)))),
            ),
            store(1, second, field(1, 3, first)),
        ];
        let mut design = plan(&[1, 3], stores.clone());
        assert!(design.clone().schedule().is_none());
        design.allow_undriven_parts = true;
        let scheduled = design.schedule().unwrap();
        assert!(matches!(scheduled.comb.as_slice(), [Stmt::Block(_)]));
        assert!(!scheduled.comb[0].retains(&scheduled.variables));
        let mut procedure = plan(&[1, 3], vec![Stmt::Block(stores)]);
        procedure.allow_undriven_parts = true;
        assert!(procedure.schedule().is_none());
    }
}

#[test]
fn partial_prefix_can_start_from_a_lane_outside_its_writes() {
    let schedule = |source, partial| {
        let mut p = plan(
            &[1, 3],
            vec![
                store(1, 0, field(1, 3, 1)),
                store(1, 1, field(1, 3, source)),
            ],
        );
        p.allow_undriven_parts = partial;
        p.schedule()
    };
    let ordered = schedule(2, true).unwrap();
    let [Stmt::Block(stores)] = &ordered.comb[..] else {
        panic!("expected an ordered chain")
    };
    assert!(matches!(&stores[0], Stmt::Store(1, pos, 1, _) if pos.store_range(1) == Some((1, 1))));
    assert!(schedule(2, false).is_none());
    assert!(schedule(0, true).is_none());
    assert!(schedule(1, true).is_none());
}

#[test]
fn feedback_uses_the_final_write_in_a_procedure() {
    let feedback = |offset| {
        plan(
            &[1, 1, 2, 1],
            vec![
                Stmt::Block(vec![
                    Stmt::Assign(2, expr(2, Op::Concat(vec![bit(0), bit(1)]))),
                    store(2, 0, bit(3)),
                ]),
                Stmt::Assign(3, field(2, 2, offset)),
            ],
        )
        .schedule()
    };
    assert!(feedback(1).is_some());
    assert!(feedback(0).is_none());
}

#[test]
fn partial_procedures_require_disjoint_drivers_and_complete_branches() {
    let driven = |offset, otherwise| {
        plan(
            &[1, 1, 2],
            vec![
                store(2, 0, bit(0)),
                Stmt::If(bit(0), vec![store(2, offset, bit(1))], otherwise),
            ],
        )
        .schedule()
    };
    assert!(driven(1, vec![store(2, 1, bit(0))]).is_some());
    assert!(driven(1, Vec::new()).is_none());
    assert!(driven(1, vec![store(2, 0, bit(0)), store(2, 1, bit(0))]).is_none());
}

#[test]
fn generated_blocks_keep_intra_lane_reads_and_reject_overlapping_parts() {
    let lane = |i, output, source, default| {
        let mut body = vec![store(2, i, bit(0))];
        if default {
            body.push(store(3, output, bit(1)));
        }
        body.push(Stmt::If(
            field(2, 2, source),
            vec![store(3, output, bit(0))],
            vec![],
        ));
        Stmt::Block(body)
    };
    let schedule = |second| {
        let mut p = plan(&[1, 1, 2, 2], vec![lane(0, 0, 0, true), second]);
        p.procedural_outputs.extend([2, 3]);
        p.try_schedule()
    };
    assert!(schedule(lane(1, 1, 1, true)).is_ok());
    assert!(schedule(lane(1, 0, 1, true)).is_err());
    assert!(schedule(lane(1, 1, 0, true)).is_err());
    assert!(schedule(lane(1, 1, 1, false)).is_err());
    let mut effect = lane(1, 1, 1, true);
    let Stmt::Block(body) = &mut effect else {
        unreachable!()
    };
    body[0] = store(2, 1, expr(1, Op::Error("checked store")));
    assert!(schedule(effect).is_err());

    // The last block connects two otherwise separate groups. Each has
    // its own full-width output as well as the shared fields.
    let mut p = plan(
        &[1, 1, 2, 2, 1, 1],
        vec![
            Stmt::Block(vec![Stmt::Assign(4, bit(0)), store(2, 0, bit(4))]),
            Stmt::Block(vec![Stmt::Assign(5, bit(1)), store(3, 0, bit(5))]),
            lane(1, 1, 1, true),
        ],
    );
    p.procedural_outputs.extend([2, 3, 4, 5]);
    assert_eq!(p.try_schedule().unwrap().comb.len(), 1);
}

#[test]
fn generated_blocks_only_move_pure_private_stores_with_their_lane() {
    let schedule = |local, extra| {
        let mut first = vec![store(2, 0, bit(0))];
        // With another output this remains a separate procedure.
        // A single store is collected as a continuous part instead.
        if extra {
            first.push(Stmt::Assign(4, bit(1)));
        }
        let mut design = plan(
            &[1, 1, 2, 1, 1],
            vec![
                Stmt::Block(first),
                Stmt::Block(vec![local, store(2, 1, bit(3))]),
            ],
        );
        design.procedural_outputs.push(2);
        design.try_schedule()
    };
    let assign = Stmt::Assign(3, bit(0));
    let local = Stmt::Blocking(Box::new(assign.clone()));
    // A blocking sample still cannot move across clock domains.
    assert_eq!(instance::pure_sample_count(&local), None);
    for extra in [false, true] {
        assert!(schedule(Stmt::Active(Box::new(assign.clone())), extra).is_err());
        let checked = Stmt::Assign(3, expr(1, Op::Error("checked local")));
        assert!(schedule(Stmt::Blocking(Box::new(checked)), extra).is_err());
        assert!(schedule(local.clone(), extra).is_ok());
    }
}

#[test]
fn a_static_read_only_needs_its_own_lane_initialized() {
    let update = |offset| {
        plan(
            &[1, 2],
            vec![Stmt::Block(vec![
                store(1, 1, bit(0)),
                store(1, 1, field(1, 2, offset)),
                store(1, 0, bit(0)),
            ])],
        )
        .schedule()
    };
    assert!(update(1).is_some());
    assert!(update(0).is_none());
}

#[test]
fn output_array_links_require_every_selected_bit_to_be_driven() {
    let link = |offset| {
        let mut design = plan(&[4, 1], Vec::new());
        design.variables[0].metadata.array_dims = vec![4];
        let mut child = plan(&[2], Vec::new());
        child.variables[0].metadata.array_dims = vec![2];
        child.variables[0].var_kind = VariableKind::Output;
        let port = design.append("child", child);
        design.comb = vec![
            Stmt::Parallel(vec![
                store(0, 1, field(port, 2, 0)),
                store(0, 2, field(port, 2, 1)),
            ]),
            Stmt::Assign(1, field(0, 4, offset)),
        ];
        design.schedule()
    };
    assert!(link(1).is_some());
    assert!(link(0).is_none());
}

#[test]
fn independent_reductions_can_feed_one_another_through_a_wire() {
    let design = |source| {
        plan(
            &[1, 1, 1, 1],
            vec![
                Stmt::Assign(3, bit(1)),
                Stmt::Block(vec![
                    Stmt::Assign(1, bit(0)),
                    Stmt::Assign(2, bit(0)),
                    Stmt::If(bit(0), vec![Stmt::Assign(1, bit(source))], Vec::new()),
                    Stmt::If(bit(3), vec![Stmt::Assign(2, bit(0))], Vec::new()),
                ]),
            ],
        )
        .schedule()
    };
    let ordered = design(0).unwrap();
    assert!(matches!(ordered.comb[1], Stmt::Assign(3, _)));
    assert!(design(3).is_none());
}

#[test]
fn feedback_projects_only_independent_lanes_and_preserves_the_control() {
    let feedback = |op, offset| {
        let data = expr(2, Op::Read(2));
        let zeros = expr(2, Op::Const(0u8.into(), BigUint::default()));
        let mux = expr(
            2,
            Op::Mux(Box::new(bit(1)), Box::new(data), Box::new(zeros.clone())),
        );
        plan(
            &[1, 1, 2, 2, 1],
            vec![
                Stmt::Assign(2, expr(2, Op::Concat(vec![bit(0), bit(4)]))),
                Stmt::Assign(3, expr(2, Op::Binary(op, Box::new(mux), Box::new(zeros)))),
                Stmt::Assign(4, field(3, 2, offset)),
            ],
        )
        .schedule()
    };
    let plan = feedback(BinaryOp::Or, 1).unwrap();
    let Stmt::Assign(
        4,
        Expr {
            op: Op::Binary(BinaryOp::Or, left, _),
            ..
        },
    ) = &plan.comb[0]
    else {
        panic!("the selected lane must be independent of the low bit")
    };
    assert!(
        matches!(&left.op, Op::Mux(c, a, _) if matches!(c.op, Op::Read(1)) && matches!(a.op, Op::Read(0)))
    );
    assert!(feedback(BinaryOp::Or, 0).is_none());
    // Addition can carry from the low bit into the selected high bit.
    assert!(feedback(BinaryOp::Add, 1).is_none());
}

#[test]
fn masked_feedback_requires_every_visible_lane_to_be_defined() {
    let schedule = |bits: u8, unknown: u8| {
        let read = expr(
            32,
            Op::Unary(UnaryOp::Ident, Box::new(expr(3, Op::Read(1)))),
        );
        let mask = expr(32, Op::Const(bits.into(), unknown.into()));
        let selected = expr(
            32,
            Op::Binary(BinaryOp::And, Box::new(read), Box::new(mask)),
        );
        let zero = expr(32, Op::Const(0u8.into(), 0u8.into()));
        let last = expr(
            1,
            Op::Binary(BinaryOp::Eq, Box::new(selected), Box::new(zero)),
        );
        plan(
            &[1, 3],
            vec![store(1, 0, bit(0)), store(1, 1, bit(0)), store(1, 2, last)],
        )
        .schedule()
    };
    assert!(schedule(3, 0).is_some());
    assert!(schedule(7, 0).is_none());
    assert!(schedule(3, 4).is_none());
}

#[test]
fn a_guarded_store_must_stay_in_the_procedures_own_lanes() {
    let schedule = |length| {
        let offset = expr(2, Op::Window(Box::new(expr(2, Op::Read(0))), 0, length));
        plan(
            &[2, 1, 3, 1],
            vec![
                store(2, 2, bit(1)),
                Stmt::Block(vec![
                    store(2, 0, expr(2, Op::Read(0))),
                    Stmt::If(bit(1), vec![Stmt::Store(2, offset, 1, bit(1))], Vec::new()),
                    Stmt::Assign(3, field(2, 3, 2)),
                ]),
            ],
        )
        .schedule()
    };
    assert!(schedule(2).is_some());
    assert!(schedule(3).is_none());
}
