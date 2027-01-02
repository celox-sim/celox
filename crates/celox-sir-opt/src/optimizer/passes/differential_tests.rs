//! Differential tests run each pass on verified SIR and use the tier-0
//! interpreter for both executions. Keep storage independent of layout.

use super::{
    BranchifyMuxPass, CoalesceStoresPass, ControlFlowSimplifyPass, GvnPass, PartialForwardPass,
    ReschedulePass, StoreLoadForwardingPass,
};
use crate::PassOptions;
use crate::ir::*;
use crate::optimizer::pipeline::pass_manager::ExecutionUnitPass;
use celox_sir::interp::{
    InterpError, InterpMachine, ResolvedAccess, StoreSnapshot, UnitExit, execute_unit,
};

type Addr = RegionedAbsoluteAddr;
type Unit = ExecutionUnit<Addr>;
type Result<T> = std::result::Result<T, InterpError>;

mod identity;

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Runtime(u32, Vec<SIRValue>),
    Capture(Vec<u32>),
    Notify(Addr, Vec<TriggerIdWithKind>, SIRValue),
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Machine {
    memory: crate::HashMap<Addr, SIRValue>,
    events: Vec<Event>,
    enabled_site: Option<u32>,
}

impl Machine {
    fn start(access: ResolvedAccess<'_>) -> usize {
        match access.offset {
            SIROffset::Dynamic(_) => (&access.dynamics[0].unwrap().payload).try_into().unwrap(),
            SIROffset::Element {
                element_width,
                bit_offset,
                dynamic_bit_offset: None,
                ..
            } => {
                let index = access.dynamics[0].unwrap();
                let index: usize = (&index.payload).try_into().unwrap();
                index * element_width + bit_offset
            }
            offset => offset.constant_bit_offset().unwrap(),
        }
    }

    fn read(&self, addr: &Addr, start: usize, bits: usize) -> SIRValue {
        let Some(word) = self.memory.get(addr) else {
            return SIRValue::new(0u8);
        };
        let mask = (num_bigint::BigUint::from(1u8) << bits) - 1u8;
        SIRValue::new_four_state(
            (&word.payload >> start) & &mask,
            (&word.mask >> start) & &mask,
        )
    }
}

impl InterpMachine<Addr> for Machine {
    fn load(&mut self, addr: &Addr, access: ResolvedAccess<'_>, bits: usize) -> Result<SIRValue> {
        Ok(self.read(addr, Self::start(access), bits))
    }

    fn store(
        &mut self,
        addr: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
        value: &SIRValue,
    ) -> Result<()> {
        let start = Self::start(access);
        let word = self
            .memory
            .entry(*addr)
            .or_insert_with(|| SIRValue::new(0u8));
        for i in 0..bits {
            word.payload
                .set_bit((start + i) as u64, value.payload.bit(i as u64));
            word.mask
                .set_bit((start + i) as u64, value.mask.bit(i as u64));
        }
        if *word == SIRValue::new(0u8) {
            self.memory.remove(addr);
        }
        Ok(())
    }

    fn commit(
        &mut self,
        src: &Addr,
        dst: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<()> {
        let v = self.load(src, access, bits)?;
        self.store(dst, access, bits, &v)
    }

    fn notify_triggers(
        &mut self,
        addr: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
        ids: &[TriggerIdWithKind],
    ) -> Result<()> {
        let v = self.load(addr, access, bits)?;
        self.events.push(Event::Notify(*addr, ids.to_vec(), v));
        Ok(())
    }

    fn notify_trigger_only_store(&mut self, addr: &Addr, ids: &[TriggerIdWithKind]) -> Result<()> {
        self.events
            .push(Event::Notify(*addr, ids.to_vec(), self.read(addr, 0, 8)));
        Ok(())
    }

    fn capture_store_range(
        &mut self,
        addr: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<StoreSnapshot> {
        let v = self.load(addr, access, bits)?;
        Ok(StoreSnapshot {
            value_words: v.payload.to_u64_digits(),
            mask_words: v.mask.to_u64_digits(),
        })
    }

    fn enable_comb_captures(
        &mut self,
        addr: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
        old: &StoreSnapshot,
        sites: &[u32],
    ) -> Result<()> {
        let now = self.capture_store_range(addr, access, bits)?;
        if old.value_words != now.value_words || old.mask_words != now.mask_words {
            self.events.push(Event::Capture(sites.to_vec()));
        }
        Ok(())
    }

    // The differential call fixtures have no frame slots.
    fn push_frame(&mut self, base: usize, _function: celox_sir::FunctionId) -> Result<()> {
        assert_eq!(base, 0);
        Ok(())
    }

    fn emit_runtime_event(&mut self, site: u32, args: &[SIRValue]) -> Result<()> {
        self.events.push(Event::Runtime(site, args.to_vec()));
        Ok(())
    }

    fn emit_comb_capture_event(
        &mut self,
        site: u32,
        args: &[SIRValue],
        fatal_error_code: Option<i64>,
        consume_enabled: bool,
    ) -> Result<()> {
        if self.enabled_site != Some(site) {
            return Ok(());
        }
        if consume_enabled {
            self.enabled_site = None;
        }
        self.emit_runtime_event(site, args)?;
        if let Some(code) = fatal_error_code {
            return Err(InterpError::Fatal(code));
        }
        Ok(())
    }

    fn enable_comb_capture_if_changed(
        &mut self,
        old: &SIRValue,
        new: &SIRValue,
        sites: &[u32],
    ) -> Result<()> {
        if old != new {
            self.events.push(Event::Capture(sites.to_vec()));
        }
        Ok(())
    }
}

fn finish(builder: SIRBuilder<Addr>) -> Unit {
    finish_with_params(builder, vec![])
}

fn finish_with_params(mut builder: SIRBuilder<Addr>, params: Vec<RegisterId>) -> Unit {
    builder.seal_block(SIRTerminator::Return);
    let (mut blocks, register_map, _) = builder.drain();
    blocks.get_mut(&BlockId(0)).unwrap().params = params;
    let unit = Unit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    unit.verify_result().unwrap();
    unit
}

fn run(unit: &Unit, four: bool) -> (Result<UnitExit>, Machine) {
    let mut machine = Machine::default();
    let exit = execute_unit(unit, &mut machine, &[], four);
    (exit, machine)
}

fn check(unit: &mut Unit, four: bool, pass: &impl ExecutionUnitPass) {
    let expected = run(unit, four);
    assert_eq!(expected.0, Ok(UnitExit::Return));
    pass.run(
        unit,
        &PassOptions {
            four_state: four,
            ..Default::default()
        },
    );
    unit.verify_result().unwrap();
    assert_eq!(run(unit, four), expected, "{}", pass.name());
}

#[test]
fn idempotent_or_does_not_change_subsequent_sign_extension() {
    for op in [BinaryOp::Or, BinaryOp::LogicOr] {
        for four in [false, true] {
            let mut builder = SIRBuilder::new();
            let bit = builder.alloc_bit(1, true);
            let unsigned = builder.alloc_bit(1, false);
            let wide = builder.alloc_bit(8, false);
            builder.emit(SIRInstruction::Imm(bit, SIRValue::new(1u8)));
            builder.emit(SIRInstruction::Binary(unsigned, bit, op, bit));
            builder.emit(SIRInstruction::Unary(wide, UnaryOp::Ident, unsigned));
            builder.emit(SIRInstruction::RuntimeEvent {
                site_id: 0,
                args: vec![wide],
            });
            check(&mut finish(builder), four, &StoreLoadForwardingPass);
        }
    }
}

fn object(region: u32) -> Addr {
    Addr {
        region,
        instance_id: InstanceId(0),
        var_id: StateObjectId::from_raw(0),
    }
}

#[test]
fn working_seed_is_a_snapshot_even_when_stable_changes() {
    let stable = object(STABLE_REGION);
    let working = object(WORKING_REGION);
    let mut b = SIRBuilder::new();
    let later = b.alloc_logic(8);
    let pending = b.alloc_logic(8);
    let store = |address, source| {
        SIRInstruction::Store(address, SIROffset::Static(0), 8, source, vec![], vec![])
    };
    let copy = |src, dst| SIRInstruction::Commit(src, dst, SIROffset::Static(0), 8, vec![]);
    b.emit(SIRInstruction::Imm(later, SIRValue::new(0xacu8)));
    b.emit(copy(stable, working));
    b.emit(store(stable, later));
    b.emit(SIRInstruction::Load(
        pending,
        working,
        SIROffset::Static(0),
        8,
    ));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![pending],
    });
    b.emit(store(working, later));
    b.emit(copy(working, stable));
    let before = finish(b);
    let mut after = before.clone();
    assert!(crate::optimizer::promote_eval_apply_working_round_trips(
        &mut after
    ));
    after.verify_result().unwrap();
    for four in [false, true] {
        let observe = |unit: &Unit| {
            let mut machine = Machine::default();
            let seed = SIRValue::new_four_state(0x35u8, if four { 0x18u8 } else { 0 });
            machine.memory.insert(stable, seed);
            assert_eq!(
                execute_unit(unit, &mut machine, &[], four),
                Ok(UnitExit::Return)
            );
            (machine.events, machine.memory.get(&stable).cloned())
        };
        assert_eq!(observe(&after), observe(&before), "four_state={four}");
    }
}

/// A second update is published through a block parameter. Its writeback
/// cannot run before the first observation or before a call that may exit.
fn check_working_writeback(fail: bool) {
    use celox_sir::{
        CallEffects, FrameLayout, FunctionId, FunctionUnit, interp::execute_unit_with_functions,
    };
    let stable = object(STABLE_REGION);
    let working = object(WORKING_REGION);
    let slot = |id| Addr {
        instance_id: InstanceId(id),
        ..stable
    };
    let mut callee = finish(SIRBuilder::new());
    callee
        .blocks
        .get_mut(&callee.entry_block_id)
        .unwrap()
        .terminator = SIRTerminator::Error(7);
    callee.verify_result().unwrap();
    let function = FunctionUnit {
        unit: callee,
        frame: FrameLayout {
            size: 0,
            slots: vec![],
        },
        effects: std::sync::Arc::new(CallEffects {
            may_fail: true,
            ..Default::default()
        }),
    };

    let mut b = SIRBuilder::new();
    let value = b.alloc_bit(8, false);
    let incoming = b.alloc_bit(8, false);
    let frame = b.alloc_bit(32, false);
    b.emit(SIRInstruction::Imm(value, SIRValue::new(0x35u8)));
    b.emit(SIRInstruction::Imm(frame, SIRValue::new(0u8)));
    let store =
        |addr, src, sites| SIRInstruction::Store(addr, SIROffset::Static(0), 8, src, vec![], sites);
    b.emit(store(working, value, vec![]));
    let next = b.new_block_with(vec![incoming]);
    b.seal_block(SIRTerminator::Jump(next, vec![value]));
    b.switch_to_block(next);
    if fail {
        b.emit(SIRInstruction::Call {
            function: FunctionId(0),
            frame,
            args: vec![],
            outputs: vec![],
            dst: None,
            effects: function.effects.clone(),
        });
    } else {
        b.emit(store(slot(1), value, vec![1]));
    }
    b.emit(store(slot(2), incoming, vec![2]));
    b.emit(SIRInstruction::Commit(
        working,
        stable,
        SIROffset::Static(0),
        8,
        vec![],
    ));
    let before = finish(b);
    let mut after = before.clone();
    assert!(crate::optimizer::promote_eval_apply_working_round_trips(
        &mut after
    ));
    after.verify_result().unwrap();
    let observe = |unit: &Unit| {
        let mut machine = Machine::default();
        let status = execute_unit_with_functions(
            unit,
            &mut machine,
            &[],
            false,
            std::slice::from_ref(&function),
        );
        machine.memory.remove(&working);
        (status, machine)
    };
    let expected = observe(&before);
    if fail {
        assert_eq!(expected.0, Err(InterpError::Fatal(7)));
        assert!(expected.1.memory.is_empty() && expected.1.events.is_empty());
    } else {
        assert_eq!(
            expected.1.events,
            [Event::Capture(vec![1]), Event::Capture(vec![2])]
        );
    }
    assert_eq!(observe(&after), expected);
}

#[test]
fn working_writeback_respects_capture_order() {
    check_working_writeback(false);
}

#[test]
fn working_writeback_does_not_cross_a_fallible_call() {
    check_working_writeback(true);
}

#[test]
fn working_writeback_keeps_a_trigger_only_alias_after_its_update() {
    let stable = object(STABLE_REGION);
    let working = object(WORKING_REGION);
    let signal = Addr {
        instance_id: InstanceId(1),
        ..stable
    };
    let trigger = TriggerIdWithKind {
        kind: DomainKind::Other,
        id: 3,
    };
    let mut b = SIRBuilder::new();
    let value = b.alloc_bit(8, false);
    let placeholder = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Imm(value, SIRValue::new(0x35u8)));
    b.emit(SIRInstruction::Store(
        working,
        SIROffset::Static(0),
        8,
        value,
        vec![],
        vec![],
    ));
    let next = b.new_block_with(vec![placeholder]);
    b.seal_block(SIRTerminator::Jump(next, vec![value]));
    b.switch_to_block(next);
    b.emit(SIRInstruction::Store(
        signal,
        SIROffset::Static(0),
        8,
        value,
        vec![],
        vec![],
    ));
    // This instruction reads the alias's first byte. Its nominal range is empty
    // and its source register carries no value to publish.
    b.emit(SIRInstruction::Store(
        signal,
        SIROffset::Static(0),
        0,
        placeholder,
        vec![trigger],
        vec![],
    ));
    b.emit(SIRInstruction::Commit(
        working,
        stable,
        SIROffset::Static(0),
        8,
        vec![],
    ));
    let before = finish(b);
    let mut after = before.clone();
    assert!(crate::optimizer::promote_eval_apply_working_round_trips(
        &mut after
    ));
    after.verify_result().unwrap();
    for four in [false, true] {
        let observe = |unit: &Unit| {
            let mut machine = Machine::default();
            assert_eq!(
                execute_unit(unit, &mut machine, &[], four),
                Ok(UnitExit::Return)
            );
            machine.memory.remove(&working);
            machine
        };
        let expected = observe(&before);
        assert_eq!(
            expected.events,
            [Event::Notify(signal, vec![trigger], SIRValue::new(0x35u8))]
        );
        assert_eq!(observe(&after), expected);
    }
}

#[test]
fn forwarding_partitions_repeated_overwrites_across_a_word_boundary() {
    for four in [false, true] {
        for width in [8, 64, 65, 137] {
            let mut builder = SIRBuilder::new();
            let slot = object(STABLE_REGION);
            let value = builder.alloc_logic(16);
            let bit = builder.alloc_logic(1);
            let base = builder.alloc_logic(width);
            let read = builder.alloc_bit(width, true);
            let next = builder.alloc_logic(width);
            let k = 61;
            builder.emit(SIRInstruction::Imm(
                value,
                SIRValue::new_four_state(0x96adu16, 0x9c66u16),
            ));
            builder.emit(SIRInstruction::Imm(bit, SIRValue::new_four_state(1u8, 1u8)));
            builder.emit(SIRInstruction::Load(
                base,
                slot,
                SIROffset::Static(k),
                width,
            ));
            builder.emit(SIRInstruction::Store(
                slot,
                SIROffset::Static(k + 1),
                6,
                value,
                vec![],
                vec![7],
            ));
            builder.emit(SIRInstruction::Store(
                slot,
                SIROffset::Static(k + 3),
                1,
                bit,
                vec![],
                vec![],
            ));
            builder.emit(SIRInstruction::Store(
                slot,
                SIROffset::Static(k + 4),
                1,
                bit,
                vec![],
                vec![],
            ));
            builder.emit(SIRInstruction::Load(
                read,
                slot,
                SIROffset::Static(k),
                width,
            ));
            builder.emit(SIRInstruction::Store(
                slot,
                SIROffset::Static(k + width - 3),
                3,
                value,
                vec![],
                vec![],
            ));
            builder.emit(SIRInstruction::Load(
                next,
                slot,
                SIROffset::Static(k),
                width,
            ));
            builder.emit(SIRInstruction::RuntimeEvent {
                site_id: 8,
                args: vec![read, next],
            });
            let mut unit = finish(builder);
            check(&mut unit, four, &PartialForwardPass);
            assert_eq!(
                unit.blocks[&BlockId(0)]
                    .instructions
                    .iter()
                    .filter(|i| matches!(i, SIRInstruction::Load(..)))
                    .count(),
                1
            );
            check(&mut unit, four, &CoalesceStoresPass::default());
            check(&mut unit, four, &ReschedulePass);
            check(&mut unit, four, &StoreLoadForwardingPass);
        }
    }
}

#[test]
fn folding_true_and_a_to_reduction_or_preserves_mixed_known_and_unknown_bits() {
    for width in [2, 64, 65, 130] {
        for swapped in [true, false] {
            let mut builder = SIRBuilder::new();
            let bits = builder.alloc_logic(width);
            let one = builder.alloc_bit(1, false);
            let result = builder.alloc_logic(1);
            stored_value(&mut builder, bits, SIRValue::new_four_state(3u8, 1u8));
            builder.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
            let (lhs, rhs) = if swapped { (one, bits) } else { (bits, one) };
            builder.emit(SIRInstruction::Binary(result, lhs, BinaryOp::LogicAnd, rhs));
            builder.emit(SIRInstruction::RuntimeEvent {
                site_id: 0,
                args: vec![result],
            });
            let mut unit = finish(builder);
            check(&mut unit, true, &ControlFlowSimplifyPass);
            assert!(unit.blocks[&BlockId(0)].instructions.iter().any(
                |inst| matches!(inst, SIRInstruction::Unary(_, UnaryOp::Or, r) if *r == bits)
            ));
            assert_eq!(
                run(&unit, true).1.events,
                [Event::Runtime(0, vec![SIRValue::new(1u8)])]
            );
        }
    }
}

#[test]
fn sccp_ident_casts_payload_and_mask_to_the_result_width() {
    for four in [false, true] {
        for width in [8, 64, 65, 129, 2] {
            let mut builder = SIRBuilder::new();
            let neg = builder.alloc_bit(4, true);
            let widened = builder.alloc_bit(width, false);
            let mixed = builder.alloc_logic(4);
            let cast = builder.alloc_logic(width);
            builder.emit(SIRInstruction::Imm(neg, SIRValue::new(15u8)));
            builder.emit(SIRInstruction::Unary(widened, UnaryOp::Ident, neg));
            builder.emit(SIRInstruction::Imm(
                mixed,
                SIRValue::new_four_state(14u8, 9u8),
            ));
            builder.emit(SIRInstruction::Unary(cast, UnaryOp::Ident, mixed));
            builder.emit(SIRInstruction::RuntimeEvent {
                site_id: 1,
                args: vec![widened, cast],
            });
            check(&mut finish(builder), four, &ControlFlowSimplifyPass);
        }
    }
}

#[test]
fn sccp_truncation_precedes_branch_selection() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let two = b.alloc_bit(2, false);
        let low = b.alloc_bit(1, false);
        let yes = b.new_block();
        let no = b.new_block();
        b.emit(SIRInstruction::Imm(two, SIRValue::new(2u8)));
        b.emit(SIRInstruction::Unary(low, UnaryOp::Ident, two));
        b.seal_block(SIRTerminator::Branch {
            cond: low,
            true_block: (yes, vec![]),
            false_block: (no, vec![]),
        });
        b.switch_to_block(yes);
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 1,
            args: vec![],
        });
        b.seal_block(SIRTerminator::Return);
        b.switch_to_block(no);
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 0,
            args: vec![],
        });
        let mut unit = finish(b);
        check(&mut unit, four, &ControlFlowSimplifyPass);
        assert!(!unit.blocks.contains_key(&yes));
    }
}

#[test]
fn sccp_binary_uses_the_declared_operand_and_result_widths() {
    for four in [false, true] {
        for width in [8, 32, 64, 65, 3] {
            let mut b = SIRBuilder::new();
            let neg = b.alloc_bit(4, true);
            let one = b.alloc_bit(8, false);
            b.emit(SIRInstruction::Imm(neg, SIRValue::new(15u8)));
            b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
            let mut args = vec![];
            for op in [
                BinaryOp::Add,
                BinaryOp::Sub,
                BinaryOp::Mul,
                BinaryOp::And,
                BinaryOp::Or,
                BinaryOp::Xor,
                BinaryOp::Shl,
                BinaryOp::Shr,
            ] {
                let dst = b.alloc_bit(width, false);
                b.emit(SIRInstruction::Binary(dst, neg, op, one));
                args.push(dst);
            }
            for op in [BinaryOp::Sub, BinaryOp::Xor] {
                let dst = b.alloc_bit(width, false);
                b.emit(SIRInstruction::Binary(dst, neg, op, neg));
                args.push(dst);
            }
            b.emit(SIRInstruction::RuntimeEvent { site_id: 0, args });
            check(&mut finish(b), four, &ControlFlowSimplifyPass);
        }
    }
}

#[test]
fn sccp_narrow_subtraction_wraps_before_materializing_the_constant() {
    let mut b = SIRBuilder::new();
    let lhs = b.alloc_bit(8, false);
    let rhs = b.alloc_bit(8, false);
    let result = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(lhs, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Imm(rhs, SIRValue::new(255u8)));
    b.emit(SIRInstruction::Binary(result, lhs, BinaryOp::Sub, rhs));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![result],
    });
    check(&mut finish(b), false, &ControlFlowSimplifyPass);
}

#[test]
fn sccp_uses_the_effective_input_planes_in_two_state_mode() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let src = b.alloc_logic(1);
        let two = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Imm(src, SIRValue::new_four_state(1u8, 1u8)));
        b.emit(SIRInstruction::Unary(two, UnaryOp::ToTwoState, src));
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 0,
            args: vec![two],
        });
        check(&mut finish(b), four, &ControlFlowSimplifyPass);
    }
}

#[test]
fn sccp_entry_arguments_are_external_even_with_a_constant_backedge() {
    let cond = RegisterId(0);
    let zero = RegisterId(1);
    let mut unit = Unit {
        entry_block_id: BlockId(0),
        blocks: [
            BasicBlock {
                id: BlockId(0),
                params: vec![cond],
                instructions: vec![
                    SIRInstruction::Imm(zero, SIRValue::new(0u8)),
                    SIRInstruction::RuntimeEvent {
                        site_id: 0,
                        args: vec![cond],
                    },
                ],
                terminator: SIRTerminator::Branch {
                    cond,
                    true_block: (BlockId(0), vec![zero]),
                    false_block: (BlockId(1), vec![]),
                },
            },
            BasicBlock {
                id: BlockId(1),
                params: vec![],
                instructions: vec![],
                terminator: SIRTerminator::Return,
            },
        ]
        .into_iter()
        .map(|block| (block.id, block))
        .collect(),
        register_map: [cond, zero]
            .map(|r| {
                (
                    r,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                )
            })
            .into_iter()
            .collect(),
    };
    let execute = |unit: &Unit| {
        unit.verify_result().unwrap();
        let mut state = Machine::default();
        let exit = execute_unit(unit, &mut state, &[SIRValue::new(1u8)], false);
        assert_eq!(exit, Ok(UnitExit::Return));
        state.events
    };
    let expected = execute(&unit);
    assert_eq!(expected.len(), 2);
    ControlFlowSimplifyPass.run(&mut unit, &PassOptions::default());
    assert_eq!(execute(&unit), expected);
}

#[test]
fn sccp_self_cancellation_respects_signed_loads_and_unknown_storage_bits() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let src = b.alloc_logic(4);
        let x = b.alloc_bit(4, true);
        let value =
            SIRValue::new_four_state(if four { 14u8 } else { 15u8 }, if four { 1u8 } else { 0u8 });
        b.emit(SIRInstruction::Imm(src, value));
        b.emit(SIRInstruction::Store(
            object(0),
            SIROffset::Static(0),
            4,
            src,
            vec![],
            vec![],
        ));
        b.emit(SIRInstruction::Load(x, object(0), SIROffset::Static(0), 4));
        let mut args = vec![];
        for op in [BinaryOp::Sub, BinaryOp::Xor, BinaryOp::And, BinaryOp::Or] {
            let dst = b.alloc_bit(if four { 4 } else { 8 }, true);
            b.emit(SIRInstruction::Binary(dst, x, op, x));
            args.push(dst);
        }
        b.emit(SIRInstruction::RuntimeEvent { site_id: 0, args });
        check(&mut finish(b), four, &ControlFlowSimplifyPass);
    }
}

#[test]
fn sccp_does_not_emit_a_masked_bit_immediate() {
    let mut b = SIRBuilder::new();
    let src = b.alloc_logic(4);
    let dst = b.alloc_bit(4, false);
    b.emit(SIRInstruction::Imm(src, SIRValue::new_four_state(7u8, 8u8)));
    b.emit(SIRInstruction::Unary(dst, UnaryOp::Ident, src));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![dst],
    });
    check(&mut finish(b), true, &ControlFlowSimplifyPass);
}

/// A value that the interpreter knows, but SCCP sees as a runtime load.
fn stored_value(b: &mut SIRBuilder<Addr>, dst: RegisterId, value: SIRValue) {
    let width = b.register(&dst).width();
    let src = b.alloc_logic(width);
    b.emit(SIRInstruction::Imm(src, value));
    b.emit(SIRInstruction::Store(
        object(0),
        SIROffset::Static(0),
        width,
        src,
        vec![],
        vec![],
    ));
    b.emit(SIRInstruction::Load(
        dst,
        object(0),
        SIROffset::Static(0),
        width,
    ));
}

#[test]
fn sccp_signed_one_bit_multiplier_is_negative_one() {
    let mut b = SIRBuilder::new();
    let one = b.alloc_bit(1, true);
    let x = b.alloc_bit(8, false);
    let y = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
    stored_value(&mut b, x, SIRValue::new(3u8));
    b.emit(SIRInstruction::Binary(y, one, BinaryOp::Mul, x));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 7,
        args: vec![y],
    });
    check(&mut finish(b), false, &ControlFlowSimplifyPass);
}

fn emit_choice(b: &mut SIRBuilder<Addr>, cond: RegisterId) {
    let one = b.alloc_bit(1, false);
    let zero = b.alloc_bit(1, false);
    let value = b.alloc_logic(1);
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Mux(value, cond, one, zero));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 17,
        args: vec![value],
    });
}

#[test]
fn dominated_mux_still_merges_arms_on_a_masked_branch_condition() {
    for param in [false, true] {
        for bit in [1u8, 0] {
            let mut b = SIRBuilder::new();
            let cond = b.alloc_bit(1, false);
            stored_value(&mut b, cond, SIRValue::new_four_state(bit, 1u8));
            let input = if param { b.alloc_bit(1, false) } else { cond };
            let selected = if param {
                b.new_block_with(vec![input])
            } else {
                b.new_block()
            };
            let other = b.new_block();
            let here = (selected, if param { vec![cond] } else { vec![] });
            let there = (other, vec![]);
            let (true_block, false_block) = if bit == 1 {
                (here, there)
            } else {
                (there, here)
            };
            b.seal_block(SIRTerminator::Branch {
                cond,
                true_block,
                false_block,
            });
            b.switch_to_block(other);
            b.seal_block(SIRTerminator::Return);
            b.switch_to_block(selected);
            emit_choice(&mut b, input);
            let mut unit = finish(b);
            assert_eq!(
                run(&unit, true).1.events,
                [Event::Runtime(17, vec![SIRValue::new_four_state(1u8, 1u8)])]
            );
            check(&mut unit, true, &ControlFlowSimplifyPass);
        }
    }
}

#[test]
fn entry_mux_cannot_infer_the_callers_argument_from_a_backedge() {
    let mut b = SIRBuilder::new();
    let input = b.alloc_bit(1, false);
    emit_choice(&mut b, input);
    let latch = b.new_block();
    let exit = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: input,
        true_block: (latch, vec![]),
        false_block: (exit, vec![]),
    });
    b.switch_to_block(latch);
    let zero = b.alloc_bit(1, false);
    stored_value(&mut b, zero, SIRValue::new(0u8));
    b.seal_block(SIRTerminator::Branch {
        cond: zero,
        true_block: (exit, vec![]),
        false_block: (BlockId(0), vec![zero]),
    });
    b.switch_to_block(exit);
    b.seal_block(SIRTerminator::Return);
    let (mut blocks, register_map, _) = b.drain();
    blocks.get_mut(&BlockId(0)).unwrap().params.push(input);
    let mut unit = Unit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    let execute = |unit: &Unit| {
        unit.verify_result().unwrap();
        let mut m = Machine::default();
        let exit = execute_unit(unit, &mut m, &[SIRValue::new(1u8)], false);
        assert_eq!(exit, Ok(UnitExit::Return));
        m.events
    };
    let expected = execute(&unit);
    assert_eq!(expected.len(), 2);
    ControlFlowSimplifyPass.run(&mut unit, &PassOptions::default());
    assert_eq!(execute(&unit), expected);
}

/// Both arms run for an X matching two wildcards, two X comparisons
/// branching on their payloads, or a selector whose high bit was dropped.
fn correlated_cases(masked: bool, op: BinaryOp) -> Unit {
    let mut b = SIRBuilder::new();
    let value = b.alloc_logic(2);
    stored_value(
        &mut b,
        value,
        if masked {
            SIRValue::new_four_state(1u8, 1u8)
        } else {
            SIRValue::new(2u8)
        },
    );
    let test2 = b.new_block();
    let done = b.new_block();
    for i in 0..2 {
        let arm = b.new_block();
        let next = if i == 0 { test2 } else { done };
        let selector = if !masked && i == 1 {
            let low = b.alloc_logic(1);
            let wide = b.alloc_logic(2);
            b.emit(SIRInstruction::Unary(low, UnaryOp::Ident, value));
            b.emit(SIRInstruction::Unary(wide, UnaryOp::Ident, low));
            wide
        } else {
            value
        };
        let k = b.alloc_bit(2, false);
        let cond = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Imm(
            k,
            SIRValue::new(if masked {
                i as u8
            } else if i == 0 {
                2
            } else {
                0
            }),
        ));
        b.emit(SIRInstruction::Binary(cond, k, op, selector));
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (arm, vec![]),
            false_block: (next, vec![]),
        });
        b.switch_to_block(arm);
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: i,
            args: vec![],
        });
        b.seal_block(SIRTerminator::Jump(next, vec![]));
        b.switch_to_block(next);
    }
    let unit = finish(b);
    assert_eq!(run(&unit, masked).1.events.len(), 2);
    unit
}

#[test]
fn case_threading_requires_a_definite_equality() {
    check(
        &mut correlated_cases(true, BinaryOp::Eq),
        true,
        &ControlFlowSimplifyPass,
    );
}

#[test]
fn case_threading_distinguishes_right_hand_wildcards() {
    check(
        &mut correlated_cases(true, BinaryOp::EqWildcard),
        true,
        &ControlFlowSimplifyPass,
    );
}

#[test]
fn case_threading_preserves_narrowing_casts() {
    check(
        &mut correlated_cases(false, BinaryOp::Eq),
        false,
        &ControlFlowSimplifyPass,
    );
}

fn sparse_ids() -> Unit {
    let mut b = SIRBuilder::new();
    let first = b.alloc_logic(8);
    let high = b.alloc_logic(8);
    b.emit(SIRInstruction::Imm(first, SIRValue::new(0x95u8)));
    b.emit(SIRInstruction::Imm(high, SIRValue::new(0xacu8)));
    for (offset, source) in [(0, first), (4, high)] {
        b.emit(SIRInstruction::Store(
            object(STABLE_REGION),
            SIROffset::Static(offset),
            4,
            source,
            vec![],
            vec![],
        ));
    }
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 5,
        args: vec![first, high],
    });
    sparse_register(finish(b), high)
}

fn sparse_register(mut unit: Unit, high: RegisterId) -> Unit {
    let last = RegisterId(usize::MAX);
    let ty = unit.register_map.remove(&high).unwrap();
    unit.register_map.insert(last, ty);
    for block in unit.blocks.values_mut() {
        for ins in &mut block.instructions {
            if let Some(dst) = ins.defined_register_mut()
                && *dst == high
            {
                *dst = last;
            }
            ins.for_each_use_mut(|r| {
                if *r == high {
                    *r = last
                }
            });
        }
    }
    unit.verify_result().unwrap();
    unit
}

#[test]
fn sparse_ids_do_not_bound_mask_inference() {
    use super::analysis::sir_analysis::{
        known_two_state_registers, known_two_state_registers_for_options,
        known_two_state_registers_with_objects,
    };

    let unit = sparse_ids();
    let options = PassOptions {
        four_state: true,
        known_two_state_objects: Some(Default::default()),
        ..Default::default()
    };
    let flags = known_two_state_registers(&unit);
    assert!(flags.contains(&RegisterId(usize::MAX)));
    assert_eq!(
        known_two_state_registers_for_options(&unit, &options).unwrap(),
        flags
    );
    assert_eq!(
        known_two_state_registers_with_objects(&unit, &Default::default(), &Default::default()),
        flags
    );
}

#[test]
fn sparse_ids_leave_room_for_store_temporaries() {
    let mut unit = sparse_ids();
    CoalesceStoresPass::default().run(&mut unit, &PassOptions::default());
    unit.verify_result().unwrap();
    assert!(
        unit.blocks[&BlockId(0)]
            .instructions
            .iter()
            .any(|i| matches!(i, SIRInstruction::Concat(..)))
    );
}

#[test]
fn sparse_ids_execute_before_and_after_optimization() {
    for four in [false, true] {
        let mut unit = sparse_ids();
        check(&mut unit, four, &CoalesceStoresPass::default());
        check(&mut unit, four, &ControlFlowSimplifyPass);
    }
}

#[test]
fn gvn_considers_operand_order_before_sign_extension() {
    for four in [false, true] {
        for (left_width, right_width, dst_width) in [
            (4, 8, 8),
            (4, 4, 8),
            (8, 4, 8),
            (4, 8, 4),
            (4, 4, 64),
            (4, 4, 65),
        ] {
            let mut b = SIRBuilder::new();
            let x = b.alloc_bit(left_width, true);
            let y = b.alloc_bit(right_width, true);
            b.emit(SIRInstruction::Imm(x, SIRValue::new(15u8)));
            b.emit(SIRInstruction::Imm(y, SIRValue::new(9u8)));
            let mut args = Vec::new();
            for op in [
                BinaryOp::Add,
                BinaryOp::Mul,
                BinaryOp::And,
                BinaryOp::Or,
                BinaryOp::Xor,
            ] {
                for (l, r) in [(x, y), (y, x)] {
                    let d = b.alloc_bit(dst_width, false);
                    b.emit(SIRInstruction::Binary(d, l, op, r));
                    args.push(d);
                }
            }
            b.emit(SIRInstruction::RuntimeEvent { site_id: 0, args });
            let mut unit = finish(b);
            check(&mut unit, four, &GvnPass);
            if dst_width <= left_width.min(right_width) {
                let count = unit.blocks[&BlockId(0)]
                    .instructions
                    .iter()
                    .filter(|i| matches!(i, SIRInstruction::Binary(..)))
                    .count();
                assert_eq!(count, 5);
            }
        }
    }
}

fn diamond(payload: u8, normalize: bool, guarded: bool) -> Unit {
    let mut b = SIRBuilder::new();
    let raw = b.alloc_bit(1, false);
    stored_value(&mut b, raw, SIRValue::new_four_state(payload, 1u8));
    let cond = if normalize {
        let control = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Unary(control, UnaryOp::ToTwoState, raw));
        control
    } else {
        raw
    };
    let yes = b.new_block();
    let no = b.new_block();
    let result = b.alloc_logic(1);
    let join = b.new_block_with(vec![result]);
    b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (yes, vec![]),
        false_block: (no, vec![]),
    });
    b.switch_to_block(yes);
    let one = b.alloc_logic(1);
    b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
    let taken = if guarded {
        let zero = b.alloc_logic(1);
        let value = b.alloc_logic(1);
        b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
        b.emit(SIRInstruction::Mux(value, raw, one, zero));
        value
    } else {
        one
    };
    b.seal_block(SIRTerminator::Jump(join, vec![taken]));
    b.switch_to_block(no);
    let alternative = b.alloc_logic(1);
    b.emit(SIRInstruction::Imm(
        alternative,
        SIRValue::new(u8::from(guarded)),
    ));
    b.seal_block(SIRTerminator::Jump(join, vec![alternative]));
    b.switch_to_block(join);
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 7,
        args: vec![result],
    });
    finish(b)
}

#[test]
fn if_conversion_requires_a_clear_condition_mask() {
    for payload in [0, 1] {
        for normalized in [false, true] {
            let mut unit = diamond(payload, normalized, false);
            check(&mut unit, true, &super::IfConversionPass::General);
            assert_eq!(unit.blocks.len() == 1, normalized);
        }
    }
}

#[test]
fn if_conversion_does_not_assume_a_raw_branch_implies_mux_truth() {
    for payload in [1, 0] {
        for normalized in [false, true] {
            let mut unit = diamond(payload, normalized, true);
            check(&mut unit, true, &super::IfConversionPass::GuardedSelect);
            assert_eq!(unit.blocks.len() == 1, normalized);
        }
    }
}

#[test]
fn if_conversion_accepts_sparse_registers() {
    let mut unit = diamond(0, true, false);
    unit.register_map
        .insert(RegisterId(usize::MAX), RegisterType::Logic { width: 1 });
    unit.verify_result().unwrap();
    check(&mut unit, true, &super::IfConversionPass::General);
    assert_eq!(unit.blocks.len(), 1);
}

fn choices(b: &mut SIRBuilder<Addr>) -> [RegisterId; 2] {
    let yes = b.alloc_bit(8, false);
    let no = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Imm(yes, SIRValue::new(5u8)));
    b.emit(SIRInstruction::Imm(no, SIRValue::new(7u8)));
    [yes, no]
}

fn choice_event(b: &mut SIRBuilder<Addr>, test: RegisterId, [yes, no]: [RegisterId; 2]) {
    let result = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Mux(result, test, yes, no));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 9,
        args: vec![result],
    });
}

#[test]
fn branchify_inverts_a_path_predicate_once() {
    let mut b = SIRBuilder::new();
    let cond = b.alloc_bit(1, false);
    let inverse = b.alloc_bit(1, false);
    let arms = choices(&mut b);
    b.emit(SIRInstruction::Imm(cond, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Unary(inverse, UnaryOp::LogicNot, cond));
    let exit = b.new_block();
    let yes = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (yes, vec![]),
        false_block: (exit, vec![]),
    });
    b.switch_to_block(exit);
    b.seal_block(SIRTerminator::Return);
    b.switch_to_block(yes);
    choice_event(&mut b, inverse, arms);
    let mut unit = finish(b);
    check(&mut unit, false, &BranchifyMuxPass);
    assert_eq!(unit.blocks[&yes].params.len(), 1);
}

#[test]
fn branchify_does_not_conflate_a_narrowed_predicate_and_its_source() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let wide = b.alloc_bit(2, false);
        let cond = b.alloc_bit(1, false);
        let arms = choices(&mut b);
        b.emit(SIRInstruction::Imm(wide, SIRValue::new(2u8)));
        b.emit(SIRInstruction::Unary(cond, UnaryOp::Ident, wide));
        let yes = b.new_block();
        let no = b.new_block();
        let join = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (yes, vec![]),
            false_block: (no, vec![]),
        });
        for arm in [yes, no] {
            b.switch_to_block(arm);
            b.seal_block(SIRTerminator::Jump(join, vec![]));
        }
        b.switch_to_block(join);
        choice_event(&mut b, wide, arms);
        check(&mut finish(b), four, &BranchifyMuxPass);
    }
}

#[test]
fn branchify_includes_switch_predecessors() {
    for indirect in [false, true] {
        let mut b = SIRBuilder::new();
        let cond = b.alloc_bit(1, false);
        let arms = choices(&mut b);
        b.emit(SIRInstruction::Imm(cond, SIRValue::new(0u8)));
        let no = b.new_block();
        let case = b.new_block();
        let join = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (join, vec![]),
            false_block: (no, vec![]),
        });
        b.switch_to_block(no);
        b.seal_block(SIRTerminator::Switch {
            selector: cond,
            cases: vec![SIRSwitchCase {
                value: 0u8.into(),
                target: join,
            }],
            default: case,
        });
        b.switch_to_block(case);
        b.seal_block(SIRTerminator::Return);
        b.switch_to_block(join);
        if indirect {
            let next = b.new_block();
            b.seal_block(SIRTerminator::Jump(next, vec![]));
            b.switch_to_block(next);
        }
        choice_event(&mut b, cond, arms);
        check(&mut finish(b), false, &BranchifyMuxPass);
    }
}

#[test]
fn branchify_keeps_loop_carried_jump_parameters() {
    let mut b = SIRBuilder::new();
    let seed = b.alloc_bit(1, false);
    let param = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(seed, SIRValue::new(0u8)));
    let back = b.new_block_with(vec![param]);
    b.seal_block(SIRTerminator::Jump(back, vec![seed]));
    b.switch_to_block(back);
    b.seal_block(SIRTerminator::Jump(back, vec![param]));
    let (blocks, register_map, _) = b.drain();
    let mut unit = Unit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    unit.verify_result().unwrap();
    BranchifyMuxPass.run(&mut unit, &PassOptions::default());
    unit.verify_result().unwrap();
}

#[test]
fn branchify_handles_sparse_block_ids() {
    let mut unit = sparse_ids();
    let mut block = unit.blocks.remove(&BlockId(0)).unwrap();
    block.id = BlockId(usize::MAX);
    unit.entry_block_id = block.id;
    unit.blocks.insert(block.id, block);
    unit.verify_result().unwrap();
    check(&mut unit, false, &BranchifyMuxPass);
}

#[test]
fn branchify_inlining_preserves_the_raw_branch_condition_type() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let arg = b.alloc_logic(1);
        let cond = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Imm(arg, SIRValue::new(1u8)));
        let test = b.new_block_with(vec![cond]);
        let yes = b.new_block();
        let no = b.new_block();
        b.seal_block(SIRTerminator::Jump(test, vec![arg]));
        b.switch_to_block(test);
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (yes, vec![]),
            false_block: (no, vec![]),
        });
        b.switch_to_block(no);
        b.seal_block(SIRTerminator::Return);
        b.switch_to_block(yes);
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 9,
            args: vec![arg],
        });
        check(&mut finish(b), four, &BranchifyMuxPass);
    }
}

#[test]
fn branchify_does_not_add_a_parameter_at_the_entry_backedge() {
    let mut b = SIRBuilder::new();
    let input = b.alloc_bit(1, false);
    let arms = choices(&mut b);
    choice_event(&mut b, input, arms);
    let back = b.new_block();
    let exit = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: input,
        true_block: (back, vec![]),
        false_block: (exit, vec![]),
    });
    b.switch_to_block(back);
    let zero = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.seal_block(SIRTerminator::Jump(BlockId(0), vec![zero]));
    b.switch_to_block(exit);
    b.seal_block(SIRTerminator::Return);
    let (mut blocks, register_map, _) = b.drain();
    blocks.get_mut(&BlockId(0)).unwrap().params.push(input);
    let mut unit = Unit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    let execute = |unit: &Unit| {
        unit.verify_result().unwrap();
        let mut m = Machine::default();
        let exit = execute_unit(unit, &mut m, &[SIRValue::new(1u8)], false);
        assert_eq!(exit, Ok(UnitExit::Return));
        m.events
    };
    let expected = execute(&unit);
    assert_eq!(expected.len(), 2);
    BranchifyMuxPass.run(&mut unit, &PassOptions::default());
    assert_eq!(execute(&unit), expected);
}

#[test]
fn branchify_keeps_comparison_widths_in_a_path_predicate() {
    for op in [
        BinaryOp::Eq,
        BinaryOp::EqWildcard,
        BinaryOp::Ne,
        BinaryOp::NeWildcard,
    ] {
        for convert_operand in [true, false] {
            let mut b = SIRBuilder::new();
            let arms = choices(&mut b);
            let wide = b.alloc_bit(2, false);
            let narrow = b.alloc_bit(1, false);
            let zero = b.alloc_bit(1, false);
            let zero_wide = b.alloc_bit(2, false);
            let cond = b.alloc_bit(1, false);
            let query = b.alloc_bit(1, false);
            b.emit(SIRInstruction::Imm(wide, SIRValue::new(2u8)));
            b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
            b.emit(SIRInstruction::Imm(zero_wide, SIRValue::new(0u8)));
            let next = b.new_block();
            let exit = b.new_block();
            b.emit(SIRInstruction::Unary(narrow, UnaryOp::Ident, wide));
            if convert_operand {
                b.emit(SIRInstruction::Binary(cond, narrow, op, zero));
                b.emit(SIRInstruction::Binary(query, wide, op, zero_wide));
            } else {
                b.emit(SIRInstruction::Binary(cond, zero, op, narrow));
                b.emit(SIRInstruction::Binary(query, zero, op, zero));
            }
            let (yes, no) = if matches!(op, BinaryOp::Eq | BinaryOp::EqWildcard) {
                (next, exit)
            } else {
                (exit, next)
            };
            b.seal_block(SIRTerminator::Branch {
                cond,
                true_block: (yes, vec![]),
                false_block: (no, vec![]),
            });
            b.switch_to_block(exit);
            b.seal_block(SIRTerminator::Return);
            b.switch_to_block(next);
            choice_event(&mut b, query, arms);
            check(&mut finish(b), false, &BranchifyMuxPass);
        }
    }
}

#[test]
fn concat_folding_reuses_gaps_and_preserves_both_planes() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let source = b.alloc_logic(12);
        let value = SIRValue::new_four_state(0xd65u16, 0x2a3u16);
        b.emit(SIRInstruction::Imm(source, value));
        let mut fields = Vec::new();
        for offset in [8, 4, 0] {
            let field = b.alloc_logic(4);
            b.emit(SIRInstruction::Slice(field, source, offset, 4));
            fields.push(field);
        }
        let packed = b.alloc_logic(12);
        b.emit(SIRInstruction::Concat(packed, fields));
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 5,
            args: vec![packed],
        });
        let mut unit = sparse_register(finish(b), packed);
        check(&mut unit, four, &super::ConcatFoldingPass::default());
        assert!(
            unit.blocks[&BlockId(0)]
                .instructions
                .iter()
                .any(|i| matches!(i, SIRInstruction::Concat(_, args) if args.len() == 1))
        );
    }
}

#[test]
fn concat_folding_does_not_wrap_load_offsets() {
    let mut b = SIRBuilder::new();
    let high = b.alloc_logic(2);
    let fields = [b.alloc_logic(1), b.alloc_logic(1), b.alloc_logic(1)];
    let packed = b.alloc_logic(3);
    b.emit(SIRInstruction::Load(
        high,
        object(STABLE_REGION),
        SIROffset::Static(usize::MAX),
        2,
    ));
    for (i, dst) in fields.into_iter().enumerate() {
        b.emit(SIRInstruction::Slice(dst, high, i % 2, 1));
    }
    b.emit(SIRInstruction::Concat(packed, fields.to_vec()));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 4,
        args: vec![packed],
    });
    check(&mut finish(b), true, &super::ConcatFoldingPass::default());
}

#[test]
fn field_rewrites_preserve_the_load_mask_policy() {
    let slot = object(STABLE_REGION);
    for split in [false, true] {
        for four in [false, true] {
            let mut b = SIRBuilder::new();
            let wide = b.alloc_logic(96);
            b.emit(SIRInstruction::Load(wide, slot, SIROffset::Static(0), 96));
            let width = if split { 32 } else { 8 };
            let mut fields = Vec::new();
            for offset in [2 * width, width, 0] {
                let part = b.alloc_logic(width);
                b.emit(if split {
                    SIRInstruction::Load(part, slot, SIROffset::Static(offset), width)
                } else {
                    SIRInstruction::Slice(part, wide, offset, width)
                });
                fields.push(part);
            }
            let pack = b.alloc_logic(3 * width);
            b.emit(SIRInstruction::Concat(pack, fields));
            b.emit(SIRInstruction::RuntimeEvent {
                site_id: 7,
                args: vec![pack],
            });
            let mut unit = finish(b);
            let execute = |eu: &Unit| {
                let mut machine = Machine::default();
                machine
                    .memory
                    .insert(slot, SIRValue::new_four_state(3u8, 12u8));
                assert_eq!(
                    execute_unit(eu, &mut machine, &[], four),
                    Ok(UnitExit::Return)
                );
                machine.events
            };
            let before = execute(&unit);
            let mut extracted = unit.clone();
            super::BitExtractPeepholePass.run(
                &mut extracted,
                &PassOptions {
                    four_state: four,
                    ..Default::default()
                },
            );
            extracted.verify_result().unwrap();
            assert_eq!(
                execute(&extracted),
                before,
                "extract split={split} four={four}"
            );
            super::ConcatFoldingPass::new(Default::default(), 128).run(
                &mut unit,
                &PassOptions {
                    four_state: four,
                    ..Default::default()
                },
            );
            unit.verify_result().unwrap();
            assert_eq!(execute(&unit), before, "split={split} four={four}");
        }
    }
}

#[test]
fn sparse_extract_and_parity_replacements_do_not_reuse_an_input() {
    let mut b = SIRBuilder::new();
    let byte = b.alloc_bit(8, false);
    stored_value(&mut b, byte, SIRValue::new(0xabu8));
    let count = b.alloc_bit(8, false);
    let mask = b.alloc_bit(8, false);
    let shifted = b.alloc_bit(8, false);
    let field = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Imm(count, SIRValue::new(2u8)));
    b.emit(SIRInstruction::Imm(mask, SIRValue::new(7u8)));
    b.emit(SIRInstruction::Binary(shifted, byte, BinaryOp::Shr, count));
    b.emit(SIRInstruction::Binary(field, shifted, BinaryOp::And, mask));
    let mut parity = None;
    for bit in [1, 3, 6] {
        let next = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Slice(next, byte, bit, 1));
        parity = Some(if let Some(prev) = parity {
            let temp = b.alloc_bit(1, false);
            b.emit(SIRInstruction::Binary(temp, prev, BinaryOp::Xor, next));
            temp
        } else {
            next
        });
    }
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![field, parity.unwrap()],
    });
    let mut unit = sparse_register(finish(b), byte);
    check(&mut unit.clone(), false, &super::BitExtractPeepholePass);
    check(&mut unit, false, &super::XorChainFoldingPass);
    check(&mut unit, false, &super::BitExtractPeepholePass);
    let instructions = &unit.blocks[&BlockId(0)].instructions;
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, SIRInstruction::Unary(_, UnaryOp::Xor, _)))
    );
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, SIRInstruction::Load(_, _, SIROffset::Static(2), 3)))
    );
}

#[test]
fn splitting_a_wide_store_uses_fresh_names_on_sparse_input() {
    let mut b = SIRBuilder::new();
    let mut args = Vec::new();
    for i in 0..6u32 {
        let part = b.alloc_bit(32, false);
        b.emit(SIRInstruction::Imm(part, SIRValue::new(i + 1)));
        args.push(part);
    }
    let whole = b.alloc_bit(192, false);
    b.emit(SIRInstruction::Concat(whole, args));
    b.emit(SIRInstruction::Store(
        object(STABLE_REGION),
        SIROffset::Static(1),
        192,
        whole,
        vec![],
        vec![],
    ));
    let mut unit = sparse_register(finish(b), whole);
    check(
        &mut unit,
        false,
        &super::SplitCoalescedStoresPass {
            max_store_width: 64,
        },
    );
    assert_eq!(
        unit.blocks[&BlockId(0)]
            .instructions
            .iter()
            .filter(|i| matches!(i, SIRInstruction::Store(_, _, 64, ..)))
            .count(),
        3
    );
}

fn check_entry_signature(pass: &impl ExecutionUnitPass) {
    // The entry has two simultaneous sources of values, the caller on the
    // first visit and the branch on the second. Only the first value is read.
    let [cond, unused, zero, one] = [0, 1, 2, 3].map(RegisterId);
    let source = Unit {
        entry_block_id: BlockId(0),
        blocks: [
            BasicBlock {
                id: BlockId(0),
                params: vec![cond, unused],
                instructions: vec![
                    SIRInstruction::Imm(zero, SIRValue::new(0u8)),
                    SIRInstruction::Imm(one, SIRValue::new(1u8)),
                    SIRInstruction::RuntimeEvent {
                        site_id: 9,
                        args: vec![cond],
                    },
                ],
                terminator: SIRTerminator::Branch {
                    cond,
                    true_block: (BlockId(0), vec![zero, one]),
                    false_block: (BlockId(1), vec![]),
                },
            },
            BasicBlock {
                id: BlockId(1),
                params: vec![],
                instructions: vec![],
                terminator: SIRTerminator::Return,
            },
        ]
        .into_iter()
        .map(|b| (b.id, b))
        .collect(),
        register_map: [cond, unused, zero, one]
            .map(|r| {
                (
                    r,
                    RegisterType::Bit {
                        width: 1,
                        signed: false,
                    },
                )
            })
            .into_iter()
            .collect(),
    };
    for four_state in [false, true] {
        let execute = |unit: &Unit| {
            unit.verify_result().unwrap();
            let mut machine = Machine::default();
            let args = [SIRValue::new(1u8), SIRValue::new(0u8)];
            (execute_unit(unit, &mut machine, &args, four_state), machine)
        };
        let expected = execute(&source);
        assert_eq!(expected.0, Ok(UnitExit::Return));
        assert_eq!(expected.1.events.len(), 2);
        let mut unit = source.clone();
        pass.run(
            &mut unit,
            &PassOptions {
                four_state,
                ..Default::default()
            },
        );
        assert_eq!(execute(&unit), expected, "{}", pass.name());
    }
}

#[test]
fn dce_preserves_entry_signature() {
    check_entry_signature(&super::DeadCodeEliminationPass);
}

#[test]
fn gvn_preserves_entry_signature() {
    check_entry_signature(&GvnPass);
}

#[test]
fn simplify_preserves_entry_signature() {
    check_entry_signature(&ControlFlowSimplifyPass);
}

#[test]
fn guarded_sinking_preserves_entry_signature() {
    check_entry_signature(&super::GuardedRegionSinkingPass);
}

// The raw branch chooses a successor using only the payload. Passing the
// tested register to a join also transports its mask.
fn outcome_group(payload: u8, normalize: bool) -> (Unit, BlockId) {
    let mut b = SIRBuilder::new();
    let raw = b.alloc_bit(1, false);
    stored_value(&mut b, raw, SIRValue::new_four_state(payload, 1u8));
    let cond = if normalize {
        let flag = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Unary(flag, UnaryOp::ToTwoState, raw));
        flag
    } else {
        raw
    };
    let params = (0..3).map(|_| b.alloc_bit(1, false)).collect::<Vec<_>>();
    let merge = b.new_block_with(params.clone());
    for _ in 0..3 {
        let next = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond,
            true_block: (merge, vec![cond; 3]),
            false_block: (next, vec![]),
        });
        b.switch_to_block(next);
    }
    b.seal_block(SIRTerminator::Jump(merge, vec![cond; 3]));
    b.switch_to_block(merge);
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 15,
        args: params,
    });
    (finish(b), merge)
}

#[test]
fn phi_outcome_preserves_masked_inputs() {
    for payload in [0u8, 1] {
        let (mut source, _) = outcome_group(payload, false);
        let word = SIRValue::new_four_state(payload, 1u8);
        assert_eq!(
            run(&source, true).1.events,
            [Event::Runtime(15, vec![word; 3])]
        );
        check(&mut source, true, &super::PhiOutcomeCompressionPass);
    }
}

#[test]
fn phi_outcome_uses_free_ids_for_clean_inputs() {
    let (mut source, merge) = outcome_group(1, true);
    source.register_map.insert(
        RegisterId(usize::MAX),
        RegisterType::Bit {
            width: 1,
            signed: false,
        },
    );
    check(&mut source, true, &super::PhiOutcomeCompressionPass);
    assert_eq!(source.blocks[&merge].params.len(), 1);
}

#[test]
fn phi_outcome_preserves_caller_arguments() {
    // Entry arguments arrive as SIRValue. A branch reads the payload,
    // but transfer and event arguments retain both planes of the value.
    let (mut source, merge) = outcome_group(0, false);
    let entry = source.blocks.get_mut(&source.entry_block_id).unwrap();
    let SIRTerminator::Branch { cond, .. } = &entry.terminator else {
        unreachable!()
    };
    entry.params.push(*cond);
    entry.instructions.clear();
    source.verify_result().unwrap();
    for four_state in [false, true] {
        let mut unit = source.clone();
        super::PhiOutcomeCompressionPass.run(
            &mut unit,
            &PassOptions {
                four_state,
                ..Default::default()
            },
        );
        unit.verify_result().unwrap();
        for payload in [0u8, 1] {
            let argument = SIRValue::new_four_state(payload, 1u8);
            let evaluate = |u: &Unit| {
                let mut m = Machine::default();
                let ret = execute_unit(u, &mut m, std::slice::from_ref(&argument), four_state);
                assert_eq!(ret, Ok(UnitExit::Return));
                m.events
            };
            assert_eq!(
                evaluate(&source),
                [Event::Runtime(15, vec![argument.clone(); 3])]
            );
            assert_eq!(evaluate(&unit), evaluate(&source));
        }
        assert_eq!(unit.blocks[&merge].params.len(), 3);
    }
}

#[test]
fn phi_outcome_distinguishes_both_ports_to_the_same_merge() {
    let mut b = SIRBuilder::new();
    let first = b.alloc_bit(1, false);
    let second = b.alloc_bit(1, false);
    let zero = b.alloc_bit(1, false);
    let one = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
    let left = b.new_block();
    let right = b.new_block();
    let outputs = (0..3).map(|_| b.alloc_bit(1, false)).collect::<Vec<_>>();
    let merge = b.new_block_with(outputs.clone());
    b.seal_block(SIRTerminator::Branch {
        cond: first,
        true_block: (left, vec![]),
        false_block: (right, vec![]),
    });
    for (block, yes, no) in [
        (left, vec![one, zero, one], vec![zero, one, one]),
        (right, vec![zero, zero, zero], vec![zero, zero, one]),
    ] {
        b.switch_to_block(block);
        b.seal_block(SIRTerminator::Branch {
            cond: second,
            true_block: (merge, yes),
            false_block: (merge, no),
        });
    }
    b.switch_to_block(merge);
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 16,
        args: outputs,
    });
    b.seal_block(SIRTerminator::Return);
    let (mut blocks, register_map, _) = b.drain();
    blocks.get_mut(&BlockId(0)).unwrap().params = vec![first, second];
    let source = Unit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    source.verify_result().unwrap();

    for four_state in [false, true] {
        let mut optimized = source.clone();
        super::PhiOutcomeCompressionPass.run(
            &mut optimized,
            &PassOptions {
                four_state,
                ..Default::default()
            },
        );
        optimized.verify_result().unwrap();
        assert_eq!(optimized.blocks[&merge].params.len(), 1);
        for x in [0u8, 1] {
            for y in [0u8, 1] {
                let args = [
                    SIRValue::new_four_state(x, 1u8),
                    SIRValue::new_four_state(y, 1u8),
                ];
                let evaluate = |unit: &Unit| {
                    let mut machine = Machine::default();
                    let exit = execute_unit(unit, &mut machine, &args, four_state);
                    assert_eq!(exit, Ok(UnitExit::Return));
                    machine.events
                };
                assert_eq!(evaluate(&source), evaluate(&optimized));
            }
        }
    }
}

/// Run a complete, verified unit with a caller argument and initial memory.
pub(super) fn run_with_memory(
    unit: &Unit,
    args: &[SIRValue],
    memory: crate::HashMap<Addr, SIRValue>,
) -> crate::HashMap<Addr, SIRValue> {
    unit.verify_result().unwrap();
    let mut m = Machine {
        memory,
        ..Default::default()
    };
    let result = execute_unit(unit, &mut m, args, false);
    assert_eq!(result, Ok(UnitExit::Return));
    assert!(m.events.is_empty());
    m.memory
}

fn check_caller(
    u: &Unit,
    arg: &SIRValue,
    four_state: bool,
    pass: &impl ExecutionUnitPass,
) -> Vec<Event> {
    let eval = |unit: &Unit| {
        unit.verify_result().unwrap();
        let mut m = Machine::default();
        let result = execute_unit(unit, &mut m, std::slice::from_ref(arg), four_state);
        assert_eq!(result, Ok(UnitExit::Return));
        m
    };
    let expected = eval(u);
    let mut optimized = u.clone();
    pass.run(
        &mut optimized,
        &PassOptions {
            four_state,
            ..Default::default()
        },
    );
    assert_eq!(eval(&optimized), expected, "{}", pass.name());
    expected.events
}

fn store_argument(write: usize, read: usize) -> Unit {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_logic(write);
    let before = b.alloc_logic(read);
    let after = b.alloc_logic(read);
    b.emit(SIRInstruction::Load(
        before,
        object(0),
        SIROffset::Static(0),
        read,
    ));
    b.emit(SIRInstruction::Store(
        object(0),
        SIROffset::Static(0),
        write,
        arg,
        vec![],
        vec![],
    ));
    b.emit(SIRInstruction::Load(
        after,
        object(0),
        SIROffset::Static(0),
        read,
    ));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 19,
        args: vec![before, after],
    });
    finish_with_params(b, vec![arg])
}

#[test]
fn forwarding_respects_the_load_mask_plane() {
    let argument = SIRValue::new_four_state(1u8, 1u8);
    for (write, read) in [(1, 1), (65, 64), (65, 65)] {
        let u = store_argument(write, read);
        for four in [false, true] {
            let actual = check_caller(&u, &argument, four, &super::StoreLoadForwardingPass);
            let value = if four || read > 64 {
                argument.clone()
            } else {
                SIRValue::new(1u8)
            };
            assert_eq!(
                actual,
                [Event::Runtime(19, vec![SIRValue::new(0u8), value])]
            );
        }
    }
}

#[test]
fn partial_forwarding_respects_the_load_mask_plane() {
    let argument = SIRValue::new_four_state(1u8, 1u8);
    for read in [2, 64, 65] {
        let u = store_argument(1, read);
        for four in [false, true] {
            check_caller(&u, &argument, four, &super::PartialForwardPass);
        }
    }
}

#[test]
fn forwarding_requires_evidence_for_algebraic_identities() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let zero = b.alloc_bit(1, false);
    let xor = b.alloc_bit(1, false);
    let reduce = b.alloc_bit(1, false);
    let clear = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.emit(SIRInstruction::Binary(xor, arg, BinaryOp::Xor, zero));
    b.emit(SIRInstruction::Unary(reduce, UnaryOp::Or, arg));
    b.emit(SIRInstruction::Unary(clear, UnaryOp::ToTwoState, arg));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 20,
        args: vec![xor, reduce, clear],
    });
    let u = finish_with_params(b, vec![arg]);
    for four in [true, false] {
        for payload in [0u8, 1] {
            let value = SIRValue::new_four_state(payload, 1u8);
            let actual = check_caller(&u, &value, four, &super::StoreLoadForwardingPass);
            let x = SIRValue::new_four_state(1u8, 1u8);
            assert_eq!(
                actual,
                [Event::Runtime(20, vec![x.clone(), x, SIRValue::new(0u8)])]
            );
        }
    }
}

#[test]
fn sccp_keeps_execution_mode_separate_from_mask_facts() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let zero = b.alloc_bit(1, false);
    let imm = b.alloc_logic(1);
    let clear = b.alloc_bit(1, false);
    let normalized = b.alloc_bit(1, false);
    let eq = b.alloc_logic(1);
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    b.emit(SIRInstruction::Imm(imm, SIRValue::new_four_state(1u8, 1u8)));
    b.emit(SIRInstruction::Unary(clear, UnaryOp::ToTwoState, imm));
    b.emit(SIRInstruction::Binary(normalized, arg, BinaryOp::Xor, zero));
    b.emit(SIRInstruction::Binary(eq, arg, BinaryOp::Eq, arg));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 21,
        args: vec![normalized, eq, clear],
    });
    let u = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        let z = SIRValue::new_four_state(0u8, 1u8);
        let actual = check_caller(&u, &z, four, &ControlFlowSimplifyPass);
        let x = SIRValue::new_four_state(1u8, 1u8);
        assert_eq!(
            actual,
            [Event::Runtime(
                21,
                vec![x.clone(), x, SIRValue::new(u8::from(!four))]
            )]
        );
    }
}

#[test]
fn sccp_does_not_treat_a_taken_edge_as_an_unmasked_caller_argument() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let selected = b.new_block();
    let other = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: arg,
        true_block: (selected, vec![]),
        false_block: (other, vec![]),
    });
    b.switch_to_block(other);
    b.seal_block(SIRTerminator::Return);
    b.switch_to_block(selected);
    emit_choice(&mut b, arg);
    let u = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        let x = SIRValue::new_four_state(1u8, 1u8);
        let actual = check_caller(&u, &x, four, &ControlFlowSimplifyPass);
        assert_eq!(actual, [Event::Runtime(17, vec![x])]);
    }
}

#[test]
fn gvn_keeps_the_mask_of_a_caller_when_packing_different_types() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let bit = b.alloc_bit(2, false);
    let logic = b.alloc_logic(2);
    b.emit(SIRInstruction::Concat(bit, vec![arg, arg]));
    b.emit(SIRInstruction::Concat(logic, vec![arg, arg]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 31,
        args: vec![bit, logic],
    });
    let unit = finish_with_params(b, vec![arg]);
    for four_state in [false, true] {
        let mut after = unit.clone();
        GvnPass.run(
            &mut after,
            &PassOptions {
                four_state,
                ..Default::default()
            },
        );
        assert!(matches!(
            after.blocks[&BlockId(0)].instructions[1],
            SIRInstruction::Concat(_, _)
        ));
        for payload in [0u8, 1] {
            let arg = SIRValue::new_four_state(payload, 1u8);
            let packed = SIRValue::new_four_state(3 * payload, 3u8);
            let events = check_caller(&unit, &arg, four_state, &GvnPass);
            assert_eq!(events, [Event::Runtime(31, vec![packed.clone(), packed])]);
        }
    }
}

#[test]
fn if_conversion_keeps_a_masked_caller_condition_in_both_modes() {
    let mut source = diamond(0, false, false);
    let entry = source.blocks.get_mut(&source.entry_block_id).unwrap();
    let SIRTerminator::Branch { cond, .. } = &entry.terminator else {
        unreachable!()
    };
    entry.params.push(*cond);
    entry.instructions.clear();
    for four_state in [false, true] {
        for payload in [0u8, 1] {
            let arg = SIRValue::new_four_state(payload, 1u8);
            let events = check_caller(&source, &arg, four_state, &super::IfConversionPass::General);
            // The branch chooses one edge even on Z or X. A Mux here
            // would instead merge the two distinct arms into X.
            assert_eq!(events, [Event::Runtime(7, vec![SIRValue::new(payload)])]);
        }
    }
}

/// Shape tests which need two-state operands explicitly clear all the
/// masks at the entry, including when called with arbitrary SIRValues.
pub(super) fn normalize_entry_arguments(u: &mut Unit) {
    let entry = u.blocks.get_mut(&u.entry_block_id).unwrap();
    let mut next = 0;
    let mut conversions = Vec::with_capacity(entry.params.len());
    for arg in &mut entry.params {
        let raw = super::analysis::shared::next_register_id(&u.register_map, &mut next);
        let ty = u.register_map[arg].clone();
        assert!(matches!(ty, RegisterType::Bit { .. }));
        u.register_map.insert(raw, ty);
        conversions.push(SIRInstruction::Unary(*arg, UnaryOp::ToTwoState, raw));
        *arg = raw;
    }
    entry.instructions.splice(0..0, conversions);
}

#[test]
fn branchify_keeps_the_merge_for_a_masked_caller_condition() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let factor = b.alloc_bit(64, false);
    let zero = b.alloc_bit(64, false);
    b.emit(SIRInstruction::Imm(factor, SIRValue::new(3u8)));
    b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
    let mut power = factor;
    for _ in 0..6 {
        let next = b.alloc_bit(64, false);
        b.emit(SIRInstruction::Binary(next, power, BinaryOp::Mul, factor));
        power = next;
    }
    let result = b.alloc_bit(64, false);
    b.emit(SIRInstruction::Mux(result, arg, power, zero));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 32,
        args: vec![result],
    });
    let source = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        for payload in [0u8, 1] {
            let cond = SIRValue::new_four_state(payload, 1u8);
            let events = check_caller(&source, &cond, four, &BranchifyMuxPass);
            let p = 3u64.pow(7);
            assert_eq!(
                events,
                [Event::Runtime(32, vec![SIRValue::new_four_state(p, p)])]
            );
        }
    }
}

#[test]
fn branchify_keeps_a_caller_conversion_in_a_path_query() {
    let mut b = SIRBuilder::new();
    let raw = b.alloc_bit(1, false);
    let clear = b.alloc_bit(1, false);
    let arms = choices(&mut b);
    b.emit(SIRInstruction::Unary(clear, UnaryOp::ToTwoState, raw));
    let taken = b.new_block();
    let exit = b.new_block();
    b.seal_block(SIRTerminator::Branch {
        cond: raw,
        true_block: (taken, vec![]),
        false_block: (exit, vec![]),
    });
    b.switch_to_block(exit);
    b.seal_block(SIRTerminator::Return);
    b.switch_to_block(taken);
    choice_event(&mut b, clear, arms);
    let source = finish_with_params(b, vec![raw]);
    for four in [false, true] {
        let x = SIRValue::new_four_state(1u8, 1u8);
        let events = check_caller(&source, &x, four, &BranchifyMuxPass);
        // The raw branch is taken, but converting X to Bit yields 0.
        assert_eq!(events, [Event::Runtime(9, vec![SIRValue::new(7u8)])]);
    }
}

#[test]
fn vectorize_keeps_broadcast_z_for_a_masked_caller() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let result = b.alloc_bit(8, false);
    b.emit(SIRInstruction::Concat(result, vec![arg; 8]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 20,
        args: vec![result],
    });
    let u = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        let z = SIRValue::new_four_state(0u8, 1u8);
        let events = check_caller(&u, &z, four, &super::VectorizeConcatPass::default());
        assert_eq!(
            events,
            [Event::Runtime(
                20,
                vec![SIRValue::new_four_state(0u8, 255u8)]
            )]
        );
    }
}

#[test]
fn vectorize_keeps_bitwise_normalization_in_a_contiguous_concat() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(4, false);
    let high = b.alloc_bit(2, false);
    let low = b.alloc_bit(2, false);
    let mask = b.alloc_bit(2, false);
    let result = b.alloc_bit(4, false);
    b.emit(SIRInstruction::Imm(mask, SIRValue::new(3u8)));
    b.emit(SIRInstruction::Slice(high, arg, 2, 2));
    b.emit(SIRInstruction::Binary(low, arg, BinaryOp::And, mask));
    b.emit(SIRInstruction::Concat(result, vec![high, low]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 21,
        args: vec![result],
    });
    let u = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        let z = SIRValue::new_four_state(0u8, 3u8);
        let events = check_caller(&u, &z, four, &super::VectorizeConcatPass::default());
        assert_eq!(
            events,
            [Event::Runtime(21, vec![SIRValue::new_four_state(3u8, 3u8)])]
        );
    }
}

#[test]
fn vectorize_respects_intermediate_widths_in_part_selection() {
    for four in [false, true] {
        for mask_cast in [false, true] {
            let mut b = SIRBuilder::new();
            let input = b.alloc_bit(4, false);
            let high = b.alloc_bit(2, false);
            let low = b.alloc_bit(2, false);
            let before = b.alloc_bit(2, false);
            let cut = b.alloc_bit(1, false);
            let after = b.alloc_bit(2, false);
            let result = b.alloc_bit(4, false);
            b.emit(SIRInstruction::Imm(input, SIRValue::new(2u8)));
            b.emit(SIRInstruction::Slice(high, input, 2, 2));
            if mask_cast {
                b.emit(SIRInstruction::Imm(before, SIRValue::new(3u8)));
            } else {
                b.emit(SIRInstruction::Slice(before, input, 0, 2));
            }
            b.emit(SIRInstruction::Unary(cut, UnaryOp::Ident, before));
            b.emit(SIRInstruction::Unary(after, UnaryOp::Ident, cut));
            if mask_cast {
                b.emit(SIRInstruction::Binary(low, input, BinaryOp::And, after));
            } else {
                b.emit(SIRInstruction::Unary(low, UnaryOp::Ident, after));
            }
            b.emit(SIRInstruction::Concat(result, vec![high, low]));
            b.emit(SIRInstruction::RuntimeEvent {
                site_id: 22,
                args: vec![result],
            });
            check(&mut finish(b), four, &super::VectorizeConcatPass::default());
        }
    }
}

#[test]
fn vectorize_keeps_truncation_after_a_shift() {
    let mut b = SIRBuilder::new();
    let input = b.alloc_bit(4, false);
    let amount = b.alloc_bit(2, false);
    let high = b.alloc_bit(2, false);
    let low = b.alloc_bit(2, false);
    let shifted = b.alloc_bit(1, false);
    let mask = b.alloc_bit(2, false);
    let result = b.alloc_bit(4, false);
    b.emit(SIRInstruction::Imm(input, SIRValue::new(8u8)));
    b.emit(SIRInstruction::Imm(amount, SIRValue::new(2u8)));
    b.emit(SIRInstruction::Imm(mask, SIRValue::new(3u8)));
    b.emit(SIRInstruction::Slice(low, input, 0, 2));
    b.emit(SIRInstruction::Binary(
        shifted,
        input,
        BinaryOp::Shr,
        amount,
    ));
    b.emit(SIRInstruction::Binary(high, shifted, BinaryOp::And, mask));
    b.emit(SIRInstruction::Concat(result, vec![high, low]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 23,
        args: vec![result],
    });
    check(
        &mut finish(b),
        false,
        &super::VectorizeConcatPass::default(),
    );
}

#[test]
fn vectorize_cannot_sign_extend_across_a_write() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let low = b.alloc_bit(2, false);
        let sign = b.alloc_bit(1, false);
        let one = b.alloc_bit(1, false);
        let result = b.alloc_bit(4, false);
        let slot = object(STABLE_REGION);
        b.emit(SIRInstruction::Load(low, slot, SIROffset::Static(0), 2));
        b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
        b.emit(SIRInstruction::Store(
            slot,
            SIROffset::Static(1),
            1,
            one,
            vec![],
            vec![],
        ));
        b.emit(SIRInstruction::Load(sign, slot, SIROffset::Static(1), 1));
        b.emit(SIRInstruction::Concat(result, vec![sign, sign, low]));
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 24,
            args: vec![result],
        });
        check(&mut finish(b), four, &super::VectorizeConcatPass::default());
    }
}

#[test]
fn vectorize_does_not_turn_an_overshift_into_a_sign_bit() {
    let mut b = SIRBuilder::new();
    let src = b.alloc_bit(1, true);
    let one = b.alloc_bit(1, false);
    let mask = b.alloc_bit(2, false);
    let low = b.alloc_bit(2, false);
    let shifted = b.alloc_bit(1, false);
    let sign = b.alloc_bit(1, false);
    let result = b.alloc_bit(4, false);
    b.emit(SIRInstruction::Imm(src, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
    b.emit(SIRInstruction::Imm(mask, SIRValue::new(3u8)));
    b.emit(SIRInstruction::Binary(low, src, BinaryOp::And, mask));
    b.emit(SIRInstruction::Binary(shifted, src, BinaryOp::Shr, one));
    b.emit(SIRInstruction::Binary(sign, shifted, BinaryOp::And, one));
    b.emit(SIRInstruction::Concat(result, vec![sign, sign, low]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 25,
        args: vec![result],
    });
    check(
        &mut finish(b),
        false,
        &super::VectorizeConcatPass::default(),
    );
}

#[test]
fn parity_preserves_repeated_unknowns_in_caller_arguments() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(2, false);
    let mut bits = Vec::new();
    for i in [0, 1, 0] {
        let bit = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Slice(bit, arg, i, 1));
        bits.push(bit);
    }
    let pair = b.alloc_bit(1, false);
    let out = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Binary(
        pair,
        bits[0],
        BinaryOp::Xor,
        bits[1],
    ));
    b.emit(SIRInstruction::Binary(out, pair, BinaryOp::Xor, bits[2]));
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 33,
        args: vec![out],
    });
    let unit = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        for payload in [0u8, 1] {
            let input = SIRValue::new_four_state(payload, 1u8);
            let actual = check_caller(&unit, &input, four, &super::XorChainFoldingPass);
            assert_eq!(
                actual,
                [Event::Runtime(33, vec![SIRValue::new_four_state(1u8, 1u8)])]
            );
        }
    }
}

#[test]
fn expansion_of_shared_xor_operands_is_bounded() {
    let mut b = SIRBuilder::new();
    let arg = b.alloc_bit(1, false);
    let mut value = b.alloc_bit(1, false);
    b.emit(SIRInstruction::Slice(value, arg, 0, 1));
    // Fully expanding the last parity would visit 2^80 leaves.
    for _ in 0..80 {
        let next = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Binary(next, value, BinaryOp::Xor, value));
        value = next;
    }
    b.emit(SIRInstruction::RuntimeEvent {
        site_id: 34,
        args: vec![value],
    });
    let u = finish_with_params(b, vec![arg]);
    for four in [false, true] {
        for input in [SIRValue::new(1u8), SIRValue::new_four_state(0u8, 1u8)] {
            check_caller(&u, &input, four, &super::XorChainFoldingPass);
        }
    }
}

fn optimize_blocks() -> super::OptimizeBlocksPass {
    super::OptimizeBlocksPass {
        skip_final_schedule: true,
        element_widths: Default::default(),
    }
}

#[test]
fn block_forwarding_requires_the_same_value_planes_as_a_reload() {
    for width in [1, 64, 65] {
        let mut b = SIRBuilder::new();
        let stored = b.alloc_logic(width);
        let loaded = b.alloc_logic(width);
        let slot = object(STABLE_REGION);
        b.emit(SIRInstruction::Store(
            slot,
            SIROffset::Static(0),
            width,
            stored,
            vec![],
            vec![],
        ));
        b.emit(SIRInstruction::Load(
            loaded,
            slot,
            SIROffset::Static(0),
            width,
        ));
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 31,
            args: vec![loaded],
        });
        let src = finish_with_params(b, vec![stored]);
        for four in [false, true] {
            let x = SIRValue::new_four_state(1u8, 1u8);
            let events = check_caller(&src, &x, four, &optimize_blocks());
            let seen = if four || width > 64 {
                x
            } else {
                SIRValue::new(1u8)
            };
            assert_eq!(events, [Event::Runtime(31, vec![seen])]);
        }
    }
}

#[test]
fn block_forwarding_preserves_an_independent_narrow_read() {
    for four in [false, true] {
        let mut b = SIRBuilder::new();
        let wide = b.alloc_logic(65);
        let bit = b.alloc_logic(1);
        let slot = object(STABLE_REGION);
        b.emit(SIRInstruction::Load(wide, slot, SIROffset::Static(0), 65));
        b.emit(SIRInstruction::Load(bit, slot, SIROffset::Static(0), 1));
        b.emit(SIRInstruction::RuntimeEvent {
            site_id: 32,
            args: vec![wide, bit],
        });
        let mut u = finish(b);
        let eval = |unit: &Unit| {
            unit.verify_result().unwrap();
            let mut m = Machine::default();
            m.memory.insert(slot, SIRValue::new_four_state(0u8, 1u8));
            assert_eq!(execute_unit(unit, &mut m, &[], four), Ok(UnitExit::Return));
            m
        };
        let expected = eval(&u);
        optimize_blocks().run(
            &mut u,
            &PassOptions {
                four_state: four,
                ..Default::default()
            },
        );
        assert_eq!(eval(&u), expected);
    }
}

#[test]
fn block_forwarding_cannot_commit_a_payload_only_load() {
    for width in [1, 64, 65] {
        for four in [false, true] {
            let mut b = SIRBuilder::new();
            let loaded = b.alloc_logic(width);
            let src = object(WORKING_REGION);
            let dst = object(STABLE_REGION);
            b.emit(SIRInstruction::Load(
                loaded,
                src,
                SIROffset::Static(0),
                width,
            ));
            b.emit(SIRInstruction::Commit(
                src,
                dst,
                SIROffset::Static(0),
                width,
                vec![],
            ));
            let mut u = finish(b);
            let eval = |unit: &Unit| {
                unit.verify_result().unwrap();
                let mut m = Machine::default();
                m.memory.insert(src, SIRValue::new_four_state(1u8, 1u8));
                assert_eq!(execute_unit(unit, &mut m, &[], four), Ok(UnitExit::Return));
                m
            };
            let expected = eval(&u);
            optimize_blocks().run(
                &mut u,
                &PassOptions {
                    four_state: four,
                    ..Default::default()
                },
            );
            assert_eq!(eval(&u), expected);
            assert_eq!(
                matches!(
                    u.blocks[&BlockId(0)].instructions[1],
                    SIRInstruction::Store(..)
                ),
                four || width > 64
            );
        }
    }
}

fn optimize_kernel(
    event: AbsoluteAddr,
    kernel: &ParallelEventKernel<Addr>,
    four: bool,
) -> ParallelEventKernel<Addr> {
    let mut update = EventUpdate::default();
    update.set(
        UpdateEntry::Transition,
        kernel.units().map(|lane| lane.unit.clone()).collect(),
    );
    let mut sir = SirProgram {
        updates: StateUpdates {
            events: [(event, update)].into_iter().collect(),
            ..Default::default()
        },
        parallel: Some(ParallelSirProgram {
            lanes: 2,
            observe: vec![],
            events: [(event, kernel.clone())].into_iter().collect(),
        }),
        processes: vec![],
        functions: vec![],
    };
    crate::optimizer::run(
        &mut crate::OptimizationContext {
            sir: &mut sir,
            design: &Default::default(),
            runtime_schema: &Default::default(),
            layout_requirements: &mut Default::default(),
        },
        &PassOptions {
            four_state: four,
            ..Default::default()
        },
    );
    sir.parallel.unwrap().events.remove(&event).unwrap()
}

#[test]
fn parallel_publication_waits_for_fallible_units() {
    let stable = object(STABLE_REGION);
    let working = object(WORKING_REGION);
    let event = stable.absolute_addr();
    let mut eval = SIRBuilder::new();
    let value = eval.alloc_logic(8);
    eval.emit(SIRInstruction::Imm(value, SIRValue::new(42u8)));
    eval.emit(SIRInstruction::Store(
        working,
        SIROffset::Static(0),
        8,
        value,
        vec![],
        vec![],
    ));
    let mut apply = SIRBuilder::new();
    apply.emit(SIRInstruction::Commit(
        working,
        stable,
        SIROffset::Static(0),
        8,
        vec![],
    ));
    let mut fail = finish(SIRBuilder::new());
    fail.blocks.get_mut(&BlockId(0)).unwrap().terminator = SIRTerminator::Error(17);
    let mut capture = SIRBuilder::new();
    capture.emit(SIRInstruction::CombCaptureEvent {
        site_id: 7,
        args: vec![],
        fatal_error_code: Some(17),
        consume_enabled: true,
    });
    let capture = finish(capture);
    let empty = finish(SIRBuilder::new());
    let eval = finish(eval);
    let apply = finish(apply);
    for (evaluations, applications, emits) in [
        (
            [eval.clone(), fail.clone()],
            [apply.clone(), empty.clone()],
            false,
        ),
        ([empty.clone(), eval.clone()], [fail, apply.clone()], false),
        (
            [eval.clone(), capture.clone()],
            [apply.clone(), empty.clone()],
            true,
        ),
        ([empty, eval], [capture, apply], true),
    ] {
        let lanes = |units: [Unit; 2]| {
            let [first, second] = units;
            vec![LaneUnit::new(0, first), LaneUnit::new(1, second)]
        };
        let kernel = ParallelEventKernel {
            evaluations: lanes(evaluations),
            applications: lanes(applications),
        };
        // Run evaluations, then applications in the order required by
        // ParallelEventKernel. A failed unit ends the event.
        let execute = |kernel: &ParallelEventKernel<Addr>, four| {
            let mut m = Machine {
                enabled_site: Some(7),
                ..Default::default()
            };
            let status = kernel.units().try_for_each(|lane| {
                lane.unit.verify_result().unwrap();
                execute_unit(&lane.unit, &mut m, &[], four).map(|_| ())
            });
            (status, m.read(&stable, 0, 8), m.events)
        };
        for four in [false, true] {
            let expected = execute(&kernel, four);
            assert_eq!(expected.0, Err(InterpError::Fatal(17)));
            assert_eq!(expected.1, SIRValue::new(0u8));
            assert_eq!(
                expected.2,
                if emits {
                    vec![Event::Runtime(7, vec![])]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                execute(&optimize_kernel(event, &kernel, four), four),
                expected
            );
        }
    }
}

#[test]
fn sparse_publication_keeps_updates_from_other_pairs() {
    let stable = object(STABLE_REGION);
    let sparse = object(SPARSE_WORKING_REGION);
    let event = stable.absolute_addr();
    let emit = |b: &mut SIRBuilder<Addr>, off, byte| {
        let r = b.alloc_logic(8);
        b.emit(SIRInstruction::Imm(r, SIRValue::new(byte)));
        b.emit(SIRInstruction::Store(
            sparse,
            SIROffset::Static(off),
            8,
            r,
            vec![],
            vec![],
        ));
    };
    let mut earlier = SIRBuilder::new();
    emit(&mut earlier, 0, 0x2au8);
    // The last evaluation reads only STABLE. Its application also
    // publishes the low byte staged by the first evaluation.
    let mut reader = SIRBuilder::new();
    let r = reader.alloc_logic(8);
    reader.emit(SIRInstruction::Load(r, stable, SIROffset::Static(0), 8));
    reader.emit(SIRInstruction::RuntimeEvent {
        site_id: 0,
        args: vec![r],
    });
    let mut apply = SIRBuilder::new();
    emit(&mut apply, 64, 0x15u8);
    apply.emit(SIRInstruction::Commit(
        sparse,
        stable,
        SIROffset::Static(0),
        72,
        vec![],
    ));
    let kernel = ParallelEventKernel {
        evaluations: vec![
            LaneUnit::new(0, finish(earlier)),
            LaneUnit::new(1, finish(reader)),
        ],
        applications: vec![
            LaneUnit::new(0, finish(SIRBuilder::new())),
            LaneUnit::new(1, finish(apply)),
        ],
    };
    let execute = |kernel: &ParallelEventKernel<Addr>, four| {
        // Both stable and backing storage start at zero. The full commit
        // has the same result as copying the two dirty chunks.
        let mut m = Machine::default();
        for lane in kernel.units() {
            lane.unit.verify_result().unwrap();
            assert_eq!(
                execute_unit(&lane.unit, &mut m, &[], four),
                Ok(UnitExit::Return)
            );
        }
        (m.read(&stable, 0, 72), m.events)
    };
    // Swapping evaluations puts both writers in the publishing pair.
    // Their two units must then count once and remain optimizable.
    let mut local = kernel.clone();
    local.evaluations.swap(0, 1);
    for four in [false, true] {
        let expected = execute(&kernel, four);
        assert_eq!(expected.0, SIRValue::new((0x15u128 << 64) | 0x2a));
        for (source, shared) in [(&kernel, true), (&local, false)] {
            let optimized = optimize_kernel(event, source, four);
            assert_eq!(execute(&optimized, four), expected);
            let commits = optimized.units().any(|lane| {
                lane.unit.blocks.values().any(|block| {
                    block.instructions.iter().any(
                        |inst| matches!(inst, SIRInstruction::Commit(src, ..) if *src == sparse),
                    )
                })
            });
            assert_eq!(commits, shared);
        }
    }
}

fn check_identity_alias(
    unit: Unit,
    src: Addr,
    dst: Addr,
    four: bool,
    status: Result<UnitExit>,
    expected: SIRValue,
    should_share: bool,
) {
    use super::memory::pass_identity_store_bypass as bypass;
    use celox_design::{ElaboratedDesign, PortTypeKind, VariableMetadata};

    let mut design = ElaboratedDesign::default();
    for address in [src, dst] {
        design.state_objects.insert(
            address.absolute_addr(),
            VariableMetadata {
                width: 8,
                is_4state: true,
                kind: DomainKind::Other,
                type_kind: PortTypeKind::Logic,
                array_dims: vec![],
                value_kind: Default::default(),
            },
        );
    }

    let (exit, before) = run(&unit, four);
    assert_eq!(exit, status);
    assert_eq!(before.read(&dst, 0, 8), expected);
    let mut sir = SirProgram {
        updates: StateUpdates {
            observe: vec![unit],
            ..Default::default()
        },
        parallel: None,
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
    // Also revalidate a proposal from a different projection of this copy.
    program
        .layout_requirements
        .state_aliases_mut()
        .insert(dst.absolute_addr(), src.absolute_addr());
    bypass::retain_final_identity_aliases(&mut program, four);
    let aliases = program.layout_requirements.state_aliases().clone();
    bypass::remove_final_identity_alias_stores(&mut program, &aliases, four);
    bypass::redirect_final_alias_accesses(&mut program, &aliases);
    let optimized = &program.sir.updates.observe[0];
    optimized.verify_result().unwrap();
    let (exit, after) = run(optimized, four);
    assert_eq!(exit, status);
    assert_eq!(before.read(&src, 0, 8), after.read(&src, 0, 8));
    assert_eq!(before.events, after.events);
    let shared = aliases.contains_key(&dst.absolute_addr());
    assert_eq!(after.read(if shared { &src } else { &dst }, 0, 8), expected);
    assert_eq!(shared, should_share);
    assert_eq!(selected, aliases);
}

#[test]
fn identity_alias_preserves_the_value_at_the_load() {
    let src = object(STABLE_REGION);
    let dst = Addr {
        var_id: StateObjectId(1),
        ..src
    };
    for four in [false, true] {
        for early in [true, false] {
            let mut builder = SIRBuilder::new();
            let copy = builder.alloc_logic(8);
            let new = builder.alloc_logic(8);
            let load = SIRInstruction::Load(copy, src, SIROffset::Static(0), 8);
            if early {
                builder.emit(load.clone());
            }
            let value = SIRValue::new_four_state(5u8, if four { 2u8 } else { 0u8 });
            builder.emit(SIRInstruction::Imm(new, value.clone()));
            builder.emit(SIRInstruction::Store(
                src,
                SIROffset::Static(0),
                8,
                new,
                vec![],
                vec![],
            ));
            if !early {
                builder.emit(load);
            }
            builder.emit(SIRInstruction::Store(
                dst,
                SIROffset::Static(0),
                8,
                copy,
                vec![],
                vec![],
            ));
            let expected = if early { SIRValue::new(0u8) } else { value };
            check_identity_alias(
                finish(builder),
                src,
                dst,
                four,
                Ok(UnitExit::Return),
                expected,
                !early,
            );
        }
    }
}

#[test]
fn identity_alias_waits_for_a_copy_that_an_error_can_skip() {
    let src = object(STABLE_REGION);
    let dst = Addr {
        var_id: StateObjectId(1),
        ..src
    };
    for four in [false, true] {
        for before_branch in [false, true] {
            let mut b = SIRBuilder::new();
            let new = b.alloc_logic(8);
            b.emit(SIRInstruction::Imm(new, SIRValue::new(5u8)));
            b.emit(SIRInstruction::Store(
                src,
                SIROffset::Static(0),
                8,
                new,
                vec![],
                vec![],
            ));
            let copy = |b: &mut SIRBuilder<Addr>| {
                let value = b.alloc_logic(8);
                b.emit(SIRInstruction::Load(value, src, SIROffset::Static(0), 8));
                b.emit(SIRInstruction::Store(
                    dst,
                    SIROffset::Static(0),
                    8,
                    value,
                    vec![],
                    vec![],
                ));
            };
            if before_branch {
                copy(&mut b);
            }
            let cond = b.alloc_logic(1);
            b.emit(SIRInstruction::Load(cond, src, SIROffset::Static(0), 1));
            let fail = b.new_block();
            let ok = b.new_block();
            b.seal_block(SIRTerminator::Branch {
                cond,
                true_block: (fail, vec![]),
                false_block: (ok, vec![]),
            });
            b.switch_to_block(fail);
            b.seal_block(SIRTerminator::Error(17));
            b.switch_to_block(ok);
            if !before_branch {
                copy(&mut b);
            }
            let expected = SIRValue::new(if before_branch { 5u8 } else { 0 });
            check_identity_alias(
                finish(b),
                src,
                dst,
                four,
                Err(InterpError::Fatal(17)),
                expected,
                before_branch,
            );
        }
    }
}

fn check_identity_shift(bits: usize) {
    let src = object(STABLE_REGION);
    let dst = Addr {
        var_id: StateObjectId(1),
        ..src
    };
    let top = 8 - bits;
    for large in [false, true] {
        let mut b = SIRBuilder::new();
        let ones = b.alloc_logic(8);
        b.emit(SIRInstruction::Imm(ones, SIRValue::new(255u8)));
        b.emit(SIRInstruction::Store(
            src,
            SIROffset::Static(0),
            8,
            ones,
            vec![],
            vec![],
        ));
        let input = b.alloc_logic(8);
        b.emit(SIRInstruction::Load(input, src, SIROffset::Static(0), 8));
        // Truncating the count to a 32-bit address would make the high
        // chunk appear to be the missing part of a full-width copy.
        let count = top as u64 + if large { 1u64 << 32 } else { 0 };
        let shift = b.alloc_logic(64);
        b.emit(SIRInstruction::Imm(shift, SIRValue::new(count)));
        let shifted = b.alloc_logic(8);
        b.emit(SIRInstruction::Binary(shifted, input, BinaryOp::Shr, shift));
        let mask = b.alloc_logic(bits);
        b.emit(SIRInstruction::Imm(mask, SIRValue::new((1u8 << bits) - 1)));
        let high = b.alloc_logic(bits);
        b.emit(SIRInstruction::Binary(high, shifted, BinaryOp::And, mask));
        let mut args = vec![high];
        for k in (0..top).step_by(bits).rev() {
            let part = b.alloc_logic(bits);
            b.emit(SIRInstruction::Load(part, src, SIROffset::Static(k), bits));
            args.push(part);
        }
        let result = b.alloc_logic(8);
        b.emit(SIRInstruction::Concat(result, args));
        b.emit(SIRInstruction::Store(
            dst,
            SIROffset::Static(0),
            8,
            result,
            vec![],
            vec![],
        ));
        let expected = SIRValue::new(if large { (1u8 << top) - 1 } else { 255 });
        check_identity_alias(
            finish(b),
            src,
            dst,
            false,
            Ok(UnitExit::Return),
            expected,
            !large,
        );
    }
}

#[test]
fn identity_shift_preserves_the_full_bit_index() {
    check_identity_shift(1);
}

#[test]
fn identity_shift_preserves_the_full_chunk_index() {
    check_identity_shift(4);
}
