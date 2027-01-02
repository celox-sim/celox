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

fn identity_observation(a: Addr, b: Addr, changed: Addr, parallel: bool) -> Unit {
    let mut builder = SIRBuilder::new();
    let before = parallel.then(|| {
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
    let different = builder.alloc_logic(1);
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
    builder.emit(SIRInstruction::Store(
        changed,
        SIROffset::Static(0),
        1,
        different,
        vec![],
        vec![],
    ));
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
