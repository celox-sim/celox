//! Late x86 predicate optimizations. Work on the allocated instruction
//! stream so physical aliases, edge copies and real flag clobbers are known.
use super::*;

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

impl EmitAssembler {
    pub(super) fn predicate_value(
        &mut self,
        assignment: &AssignmentMap,
        dst: VReg,
        kind: CmpKind,
    ) -> Result<(), IcedError> {
        let reg = resolve(assignment, dst);
        let byte = preg_to_reg8(reg);
        // SETcc preserves bits 8..63. Query the old physical destination
        // before appending it, even when it also holds a comparison input.
        let extend = match self.predicates.operand(dst, reg) {
            Predicate::LowByte(_) => false,
            Predicate::Full(reg) => !self.machine_facts().zero_above_byte(reg),
        };
        emit_setcc(self, byte, kind)?;
        if extend {
            self.movzx(preg_to_reg32(reg), byte)?;
        }
        self.machine_facts().record_comparison(dst, reg, kind);
        Ok(())
    }

    pub(super) fn predicate_flags(
        &mut self,
        assignment: &AssignmentMap,
        cond: VReg,
    ) -> Result<CmpKind, IcedError> {
        let reg = resolve(assignment, cond);
        if let Some(kind) = self.machine_facts().comparison(cond, reg) {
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
