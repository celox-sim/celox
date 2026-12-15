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
