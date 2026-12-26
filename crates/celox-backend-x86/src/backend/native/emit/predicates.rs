//! Late x86 predicate optimizations. Work on the allocated instruction
//! stream so physical aliases, edge copies and real flag clobbers are known.
use super::*;
use iced_x86::{Instruction, Mnemonic as M, OpKind as K, Register};

/// What the uses of a comparison require. A byte store and a byte test
/// can observe only the SETcc result. Other uses require all 64 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Predicate {
    LowByte(AsmRegister8),
    Full(PhysReg),
}

#[derive(Default)]
pub(super) struct Predicates {
    pub(super) byte_only: HashSet<VReg>,
    // Last SETcc result and the assembler position immediately after it.
    last: Option<(VReg, CmpKind, usize)>,
}

impl Predicates {
    fn operand(&self, value: VReg, reg: PhysReg) -> Predicate {
        if self.byte_only.contains(&value) {
            Predicate::LowByte(preg_to_reg8(reg))
        } else {
            Predicate::Full(reg)
        }
    }

    pub(super) fn prepare(&mut self, func: &MFunction, uses: &HashMap<VReg, usize>) {
        // Only a byte store and a select condition may consume the result.
        // All other uses (including edge copies and select arms) require
        // the canonical zero-extended value.
        for block in &func.blocks {
            let mut conditions = HashSet::default();
            for inst in &block.insts {
                if let MInst::Select { cond, .. } = inst {
                    conditions.insert(*cond);
                }
            }
            for pair in block.insts.windows(2) {
                let (MInst::Cmp { dst, .. } | MInst::CmpImm { dst, .. }) = pair[0] else {
                    continue;
                };
                if matches!(pair[1], MInst::Store { src, size: OpSize::S8, .. } if src == dst)
                    && uses.get(&dst) == Some(&2)
                    && conditions.contains(&dst)
                {
                    self.byte_only.insert(dst);
                }
            }
        }
    }
}

fn writes(i: &Instruction, reg: PhysReg) -> bool {
    if i.op0_kind() != K::Register {
        return false;
    }
    let dst = i.op0_register();
    dst == Register::from(preg_to_reg64(reg))
        || dst == Register::from(preg_to_reg32(reg))
        || dst == Register::from(preg_to_reg16(reg))
        || dst == Register::from(preg_to_reg8(reg))
}

// Only skip instructions with explicit destinations and no flag effects.
// In particular do not look through calls, edge branches or unknown opcodes.
fn transparent(i: &Instruction) -> bool {
    matches!(
        i.mnemonic(),
        M::Mov | M::Movzx | M::Movsx | M::Movsxd | M::Movq | M::Lea
    )
}

impl EmitAssembler {
    pub(super) fn predicate_value(
        &mut self,
        assignment: &AssignmentMap,
        dst: VReg,
        kind: CmpKind,
    ) -> Result<(), IcedError> {
        let reg = resolve(assignment, dst);
        let byte = preg_to_reg8(reg);
        emit_setcc(self, byte, kind)?;
        if let Predicate::Full(reg) = self.predicates.operand(dst, reg) {
            self.movzx(preg_to_reg32(reg), byte)?;
        }
        self.predicates.last = Some((dst, kind, self.instructions().len()));
        Ok(())
    }

    pub(super) fn predicate_flags(
        &mut self,
        assignment: &AssignmentMap,
        cond: VReg,
    ) -> Result<CmpKind, IcedError> {
        let reg = resolve(assignment, cond);
        if let Some((x, kind, end)) = self.predicates.last
            && x == cond
            && end > self.label_start
            && self.instructions().len().saturating_sub(end) <= 12
            && end <= self.instructions().len()
            && self.instructions()[end..]
                .iter()
                .all(|i| transparent(i) && !writes(i, reg))
        {
            return Ok(kind);
        }
        self.test_predicate(cond, reg)?;
        Ok(CmpKind::Ne)
    }

    /// Both register and memory selects must test exactly the bits the
    /// materialization made valid. Nothing constrains the rest of a byte value.
    pub(super) fn test_predicate(&mut self, cond: VReg, reg: PhysReg) -> Result<(), IcedError> {
        match self.predicates.operand(cond, reg) {
            Predicate::LowByte(byte) => self.test(byte, byte),
            Predicate::Full(reg) => self.test_zero(reg),
        }
    }

    pub(super) fn select_flags(
        &mut self,
        assignment: &AssignmentMap,
        dst: VReg,
        t: VReg,
        f: VReg,
        kind: CmpKind,
    ) -> Result<(), IcedError> {
        let reg = |v| preg_to_reg64(resolve(assignment, v));
        let (d, tv, fv) = (reg(dst), reg(t), reg(f));
        if d == tv {
            arithmetic::emit_inverse_cmovcc(self, d, fv, kind)
        } else {
            if d != fv {
                self.mov(d, fv)?;
            }
            arithmetic::emit_cmovcc(self, d, tv, kind)
        }
    }
}
