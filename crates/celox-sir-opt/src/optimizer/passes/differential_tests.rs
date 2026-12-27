//! Differential tests run each pass on verified SIR and use the tier-0
//! interpreter for both executions. Keep storage independent of layout.

use super::{CoalesceStoresPass, ControlFlowSimplifyPass};
use crate::PassOptions;
use crate::ir::*;
use crate::optimizer::pipeline::pass_manager::ExecutionUnitPass;
use celox_sir::interp::{
    InterpError, InterpMachine, ResolvedAccess, StoreSnapshot, UnitExit, execute_unit,
};

type Addr = RegionedAbsoluteAddr;
type Unit = ExecutionUnit<Addr>;
type Result<T> = std::result::Result<T, InterpError>;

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
}

impl Machine {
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
        Ok(self.read(addr, access.offset.constant_bit_offset().unwrap(), bits))
    }

    fn store(
        &mut self,
        addr: &Addr,
        access: ResolvedAccess<'_>,
        bits: usize,
        value: &SIRValue,
    ) -> Result<()> {
        let start = access.offset.constant_bit_offset().unwrap();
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

    fn emit_runtime_event(&mut self, site: u32, args: &[SIRValue]) -> Result<()> {
        self.events.push(Event::Runtime(site, args.to_vec()));
        Ok(())
    }

    fn emit_comb_capture_event(
        &mut self,
        _: u32,
        _: &[SIRValue],
        _: Option<i64>,
        _: bool,
    ) -> Result<()> {
        unreachable!("no capture consumer in these units")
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

fn finish(mut builder: SIRBuilder<Addr>) -> Unit {
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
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

fn object(region: u32) -> Addr {
    Addr {
        region,
        instance_id: InstanceId(0),
        var_id: StateObjectId::from_raw(0),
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
