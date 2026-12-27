//! Rebuild a repeated Load from an earlier Load and intervening Stores.
//! The pieces partition its logical bit range, in LSB-first order. Keep
//! offsets into the original registers until a second Load actually needs
//! them so overwritten pieces never allocate temporary registers.

use super::pass_manager::ExecutionUnitPass;
use crate::HashMap;
use crate::PassOptions;
use crate::ir::*;

pub(in crate::optimizer) struct PartialForwardPass;

impl ExecutionUnitPass for PartialForwardPass {
    fn name(&self) -> &'static str {
        "partial_store_load_forward"
    }

    fn handles_calls(&self) -> bool {
        true
    }

    fn run(&self, eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, options: &PassOptions) {
        let known = if options.four_state {
            None
        } else {
            super::sir_analysis::proven_clear_registers(eu, options)
        };
        let mut reg_counter = eu.register_map.keys().map(|r| r.0).max().unwrap_or(0);

        for block in eu.blocks.values_mut() {
            partial_forward_block(
                block,
                &mut eu.register_map,
                &mut reg_counter,
                options.four_state,
                known.as_ref(),
            );
        }
    }
}

/// Bits [start, end) of the object are held at bit `low` of `src`.
#[derive(Clone, Copy)]
struct Piece {
    start: usize,
    end: usize,
    src: RegisterId,
    low: usize,
}

impl Piece {
    fn new(src: RegisterId, start: usize, bits: usize) -> Option<Self> {
        if bits == 0 {
            return None;
        }
        let end = start.checked_add(bits)?;
        Some(Self {
            start,
            end,
            src,
            low: 0,
        })
    }

    fn contains(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    fn left(self, cut: usize) -> Option<Self> {
        (self.start < cut).then_some(Self {
            end: self.end.min(cut),
            ..self
        })
    }

    fn right(self, cut: usize) -> Option<Self> {
        if self.end <= cut {
            return None;
        }
        let skip = cut.saturating_sub(self.start);
        Some(Self {
            start: self.start + skip,
            low: self.low + skip,
            ..self
        })
    }
}

struct VarState {
    base: Piece,
    pieces: Vec<Piece>,
}

impl VarState {
    fn overlay(&mut self, write: Piece) {
        let old = if self.pieces.is_empty() {
            std::slice::from_ref(&self.base)
        } else {
            &self.pieces
        };
        let mut next = Vec::with_capacity(old.len() + 2);
        next.extend(old.iter().filter_map(|p| p.left(write.start)));
        next.push(write);
        next.extend(old.iter().filter_map(|p| p.right(write.end)));
        self.pieces = next;
    }
}

fn partial_forward_block(
    block: &mut BasicBlock<RegionedAbsoluteAddr>,
    register_map: &mut HashMap<RegisterId, RegisterType>,
    reg_counter: &mut usize,
    four_state: bool,
    known: Option<&crate::HashSet<RegisterId>>,
) {
    let mut var_states: HashMap<RegionedAbsoluteAddr, VarState> = HashMap::default();
    let old = std::mem::take(&mut block.instructions);
    let mut code = Vec::with_capacity(old.len());

    for inst in old {
        match &inst {
            SIRInstruction::Load(dst, addr, SIROffset::Static(off), width) => {
                if let Some(base) = Piece::new(*dst, *off, *width) {
                    let state = VarState {
                        base,
                        pieces: Vec::new(),
                    };
                    if let Some(previous) = var_states.insert(*addr, state)
                        && previous.base.start == base.start
                        && previous.base.end == base.end
                        && !previous.pieces.is_empty()
                    {
                        synthesize_load(
                            *dst,
                            &previous.pieces,
                            register_map,
                            reg_counter,
                            &mut code,
                        );
                        continue;
                    }
                } else {
                    var_states.remove(addr);
                }
            }
            SIRInstruction::Store(addr, SIROffset::Static(off), width, src, triggers, _)
                if triggers.is_empty() =>
            {
                if let Some(state) = var_states.get_mut(addr)
                    && let Some(write) = Piece::new(*src, *off, *width)
                    && state.base.contains(write)
                    && super::sir_analysis::can_forward_planes(
                        four_state,
                        state.base.end - state.base.start,
                        *src,
                        known,
                    )
                {
                    state.overlay(write);
                } else {
                    var_states.remove(addr);
                }
            }
            _ => {
                // Dynamic or packed Stores, Commits and opaque writes can
                // invalidate a previously loaded range.
                if let Some(write) = inst.memory_write() {
                    var_states.remove(write.addr);
                }
                match inst.opaque_written_objects() {
                    Some(objects) => {
                        for object in objects {
                            var_states.remove(object);
                        }
                    }
                    None => var_states.clear(),
                }
            }
        }
        code.push(inst);
    }

    block.instructions = code;
}

fn synthesize_load(
    dst: RegisterId,
    pieces: &[Piece],
    register_map: &mut HashMap<RegisterId, RegisterType>,
    reg_counter: &mut usize,
    code: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
) {
    let mut args = Vec::with_capacity(pieces.len());
    for p in pieces {
        let width = p.end - p.start;
        let arg = if p.low == 0 && register_map[&p.src].width() == width {
            p.src
        } else {
            let tmp = alloc_reg(register_map, reg_counter, width);
            code.push(SIRInstruction::Slice(tmp, p.src, p.low, width));
            tmp
        };
        args.push(arg);
    }
    // Preserve the Load's declared type, including signedness.
    if args.len() == 1 {
        code.push(SIRInstruction::Unary(dst, UnaryOp::Ident, args[0]));
    } else {
        args.reverse(); // Concat consumes MSB first.
        code.push(SIRInstruction::Concat(dst, args));
    }
}

fn alloc_reg(
    register_map: &mut HashMap<RegisterId, RegisterType>,
    counter: &mut usize,
    width: usize,
) -> RegisterId {
    let reg = super::shared::next_register_id(register_map, counter);
    register_map.insert(reg, RegisterType::Logic { width });
    reg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{AbsoluteAddr, InstanceId, STABLE_REGION};
    use celox_design::StateObjectId as VarId;

    fn address() -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            AbsoluteAddr {
                instance_id: InstanceId(0),
                var_id: VarId::from_raw(0),
            },
        )
    }

    fn logic(width: usize) -> RegisterType {
        RegisterType::Logic { width }
    }

    #[test]
    fn forwards_a_narrow_store_into_a_following_full_load() {
        let base = RegisterId(0);
        let overlay = RegisterId(1);
        let result = RegisterId(2);
        let mut block = BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![
                SIRInstruction::Load(base, address(), SIROffset::Static(0), 8),
                SIRInstruction::Store(
                    address(),
                    SIROffset::Static(2),
                    2,
                    overlay,
                    Vec::new(),
                    Vec::new(),
                ),
                SIRInstruction::Load(result, address(), SIROffset::Static(0), 8),
            ],
            terminator: SIRTerminator::Return,
        };
        let mut registers = [(base, logic(8)), (overlay, logic(2)), (result, logic(8))]
            .into_iter()
            .collect();
        let mut next = 2;

        partial_forward_block(&mut block, &mut registers, &mut next, true, None);

        assert_eq!(
            block
                .instructions
                .iter()
                .filter(|instruction| matches!(instruction, SIRInstruction::Load(..)))
                .count(),
            1
        );
        assert!(matches!(
            block.instructions.last(),
            Some(SIRInstruction::Concat(dst, arguments))
                if *dst == result && arguments.contains(&overlay)
        ));
    }

    #[test]
    fn a_partially_overlapping_store_preserves_both_sides_of_the_old_overlay() {
        let base = RegisterId(0);
        let old = RegisterId(1);
        let new = RegisterId(2);
        let result = RegisterId(3);
        let mut block = BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![
                SIRInstruction::Load(base, address(), SIROffset::Static(0), 8),
                SIRInstruction::Store(
                    address(),
                    SIROffset::Static(2),
                    3,
                    old,
                    Vec::new(),
                    Vec::new(),
                ),
                SIRInstruction::Store(
                    address(),
                    SIROffset::Static(3),
                    1,
                    new,
                    Vec::new(),
                    Vec::new(),
                ),
                SIRInstruction::Load(result, address(), SIROffset::Static(0), 8),
            ],
            terminator: SIRTerminator::Return,
        };
        let mut registers = [
            (base, logic(8)),
            (old, logic(3)),
            (new, logic(1)),
            (result, logic(8)),
        ]
        .into_iter()
        .collect();
        let mut next = 3;

        partial_forward_block(&mut block, &mut registers, &mut next, true, None);

        let preserved = block
            .instructions
            .iter()
            .filter_map(|instruction| match instruction {
                SIRInstruction::Slice(_, source, offset, width) if *source == old => {
                    Some((*offset, *width))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(preserved, vec![(0, 1), (2, 1)]);
        assert_eq!(
            block
                .instructions
                .iter()
                .filter(|instruction| matches!(instruction, SIRInstruction::Load(..)))
                .count(),
            1
        );
    }

    #[test]
    fn a_dynamic_store_invalidates_the_forwarding_state() {
        let base = RegisterId(0);
        let offset = RegisterId(1);
        let overlay = RegisterId(2);
        let result = RegisterId(3);
        let mut block = BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: vec![
                SIRInstruction::Load(base, address(), SIROffset::Static(0), 8),
                SIRInstruction::Store(
                    address(),
                    SIROffset::Dynamic(offset),
                    1,
                    overlay,
                    Vec::new(),
                    Vec::new(),
                ),
                SIRInstruction::Load(result, address(), SIROffset::Static(0), 8),
            ],
            terminator: SIRTerminator::Return,
        };
        let mut registers = [
            (base, logic(8)),
            (offset, logic(3)),
            (overlay, logic(1)),
            (result, logic(8)),
        ]
        .into_iter()
        .collect();
        let mut next = 3;

        partial_forward_block(&mut block, &mut registers, &mut next, true, None);

        assert_eq!(
            block
                .instructions
                .iter()
                .filter(|instruction| matches!(instruction, SIRInstruction::Load(..)))
                .count(),
            2
        );
    }

    fn round_trip(
        base_offset: usize,
        dst_type_signed: bool,
    ) -> ExecutionUnit<RegionedAbsoluteAddr> {
        let mut builder = celox_sir::SIRBuilder::new();
        let base = builder.alloc_logic(8);
        let overlay = builder.alloc_bit(8, false);
        let result = builder.alloc_bit(8, dst_type_signed);
        builder.emit(SIRInstruction::Load(
            base,
            address(),
            SIROffset::Static(base_offset),
            8,
        ));
        builder.emit(SIRInstruction::Imm(overlay, SIRValue::new(0xfdu8)));
        builder.emit(SIRInstruction::Store(
            address(),
            SIROffset::Static(base_offset + 2),
            2,
            overlay,
            vec![],
            vec![],
        ));
        builder.emit(SIRInstruction::Load(
            result,
            address(),
            SIROffset::Static(base_offset),
            8,
        ));
        builder.seal_block(SIRTerminator::Return);
        let (blocks, register_map, _) = builder.drain();
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        };
        unit.verify_result().unwrap();
        PartialForwardPass.run(&mut unit, &PassOptions::default());
        unit
    }

    #[test]
    fn wider_source_contributes_only_its_stored_low_bits() {
        let unit = round_trip(0, false);
        unit.verify_result().unwrap();
        let instructions = &unit.blocks[&BlockId(0)].instructions;
        assert!(
            instructions
                .iter()
                .any(|inst| matches!(inst, SIRInstruction::Slice(_, RegisterId(1), 0, 2)))
        );
        assert!(matches!(
            instructions.last(),
            Some(SIRInstruction::Concat(..))
        ));
    }

    #[test]
    fn synthesized_load_preserves_signed_result_type() {
        let unit = round_trip(0, true);
        assert_eq!(
            unit.register_map[&RegisterId(2)],
            RegisterType::Bit {
                width: 8,
                signed: true
            }
        );
        unit.verify_result().unwrap();
    }

    #[test]
    fn unrepresentable_base_end_does_not_wrap() {
        let unit = round_trip(usize::MAX - 3, false);
        unit.verify_result().unwrap();
        assert!(matches!(
            unit.blocks[&BlockId(0)].instructions.last(),
            Some(SIRInstruction::Load(..))
        ));
    }
}
