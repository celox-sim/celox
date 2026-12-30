//! Physical register facts for the append-only instruction stream. Process
//! each instruction at most once, on demand, and forget everything at labels.
//! Keep the effects conservative even for instructions the MIR rarely emits.
use super::*;
use iced_x86::{Instruction, Mnemonic as M, Register};

#[derive(Clone, Copy, Default)]
enum Flags {
    #[default]
    Unknown,
    /// SETcc captured this comparison, and both the flags and value survive.
    Comparison(VReg, Register, CmpKind),
    /// Only ZF describes the full register. Other flags are unconstrained.
    Zero(Register),
}

#[derive(Default)]
pub(super) struct MachineFacts {
    next: usize,
    flags: Flags,
    // One bit per physical GPR. Set iff we know bits 8..63 are all zero.
    known_byte: u16,
    // One bit per physical XMM register. Set iff we know low 64 bits have bits 8..63 all zero.
    known_byte_xmm: u32,
}

struct Effect {
    /// Enclosing register even for a partial or conditional write (including AH).
    write: Register,
    flags: FlagEffect,
}

enum FlagEffect {
    Preserve,
    Zero(Register),
    Clobber,
}

/// Only classify instructions whose sole possible register write is operand 0.
/// Unknown effects are a barrier, including calls and control transfers.
fn effect(i: &Instruction) -> Option<Effect> {
    let dst = if i.op0_kind() == iced_x86::OpKind::Register {
        i.op0_register()
    } else {
        Register::None
    };
    let flags = match i.mnemonic() {
        // A narrow TEST leaves the upper bits unchanged, so its ZF
        // cannot answer a full-width query.
        M::Test
            if dst.is_gpr64()
                && i.op1_kind() == iced_x86::OpKind::Register
                && i.op1_register() == dst =>
        {
            return Some(Effect {
                write: Register::None,
                flags: FlagEffect::Zero(dst),
            });
        }
        M::Mov
        | M::Movzx
        | M::Movsx
        | M::Movsxd
        | M::Movq
        | M::Lea
        | M::Cmove
        | M::Cmovne
        | M::Cmovb
        | M::Cmovbe
        | M::Cmova
        | M::Cmovae
        | M::Cmovl
        | M::Cmovle
        | M::Cmovg
        | M::Cmovge
        | M::Sete
        | M::Setne
        | M::Setb
        | M::Setbe
        | M::Seta
        | M::Setae
        | M::Setl
        | M::Setle
        | M::Setg
        | M::Setge => {
            debug_assert_eq!(i.rflags_modified(), 0);
            FlagEffect::Preserve
        }
        M::And | M::Or | M::Xor | M::Add | M::Sub | M::Inc | M::Dec | M::Neg => {
            if dst.is_gpr32() || dst.is_gpr64() {
                // A 32-bit write also clears the high half, so ZF is valid for all 64 bits.
                FlagEffect::Zero(dst.full_register())
            } else if i.op0_kind() == iced_x86::OpKind::Memory {
                FlagEffect::Clobber
            } else {
                return None;
            }
        }
        M::Cmp | M::Test => {
            return Some(Effect {
                write: Register::None,
                flags: FlagEffect::Clobber,
            });
        }
        M::Shr
        | M::Shl
        | M::Sar
        | M::Not
        | M::Andn
        | M::Popcnt
        | M::Tzcnt
        | M::Lzcnt
        | M::Bsf
        | M::Bsr
        | M::Bextr
        | M::Pext
        | M::Pdep
        | M::Shrx
        | M::Shlx
        | M::Sarx => FlagEffect::Clobber,
        _ => return None,
    };
    Some(Effect {
        write: if dst.is_xmm() {
            dst
        } else {
            dst.full_register()
        },
        flags,
    })
}

fn imm_is_byte(i: &Instruction, op: u32) -> bool {
    use iced_x86::OpKind as K;
    matches!(
        i.op_kind(op),
        K::Immediate8
            | K::Immediate8to32
            | K::Immediate8to64
            | K::Immediate32
            | K::Immediate32to64
            | K::Immediate64
    ) && i.immediate(op) <= u8::MAX as u64
}

fn gpr_is_byte(known_byte: u16, i: &Instruction, op: u32) -> bool {
    if i.op_kind(op) != iced_x86::OpKind::Register {
        return false;
    }
    let reg = i.op_register(op);
    (reg.is_gpr32() || reg.is_gpr64()) && (known_byte & (1 << reg.full_register().number())) != 0
}

fn next_known_byte(
    known_byte: u16,
    known_byte_xmm: u32,
    i: &Instruction,
    dst_was_byte: bool,
) -> bool {
    use iced_x86::{Code, OpKind as K};
    let raw_dst = i.op0_register();
    if matches!(
        i.mnemonic(),
        M::Sete
            | M::Setne
            | M::Setb
            | M::Setbe
            | M::Seta
            | M::Setae
            | M::Setl
            | M::Setle
            | M::Setg
            | M::Setge
    ) {
        // SETcc writes only bits 0..7 and leaves bits 8..63 unchanged.
        return dst_was_byte
            && raw_dst.is_gpr8()
            && !matches!(
                raw_dst,
                Register::AH | Register::BH | Register::CH | Register::DH
            );
    }
    if !raw_dst.is_gpr32() && !raw_dst.is_gpr64() {
        return false;
    }
    match i.mnemonic() {
        M::Movzx => matches!(i.code(), Code::Movzx_r32_rm8 | Code::Movzx_r64_rm8),
        M::Popcnt | M::Tzcnt | M::Lzcnt => true,
        M::Mov => imm_is_byte(i, 1) || gpr_is_byte(known_byte, i, 1),
        M::Movq => {
            raw_dst.is_gpr64()
                && i.op1_kind() == K::Register
                && i.op1_register().is_xmm()
                && (known_byte_xmm & (1 << i.op1_register().number())) != 0
        }
        M::And => dst_was_byte || imm_is_byte(i, 1) || gpr_is_byte(known_byte, i, 1),
        M::Andn => gpr_is_byte(known_byte, i, 2),
        M::Or => dst_was_byte && (imm_is_byte(i, 1) || gpr_is_byte(known_byte, i, 1)),
        M::Xor => {
            (i.op1_kind() == K::Register && i.op1_register() == raw_dst)
                || (dst_was_byte && (imm_is_byte(i, 1) || gpr_is_byte(known_byte, i, 1)))
        }
        M::Cmove
        | M::Cmovne
        | M::Cmovb
        | M::Cmovbe
        | M::Cmova
        | M::Cmovae
        | M::Cmovl
        | M::Cmovle
        | M::Cmovg
        | M::Cmovge => dst_was_byte && gpr_is_byte(known_byte, i, 1),
        M::Shr => {
            dst_was_byte
                || (i.op1_kind() == K::Immediate8
                    && ((raw_dst.is_gpr64() && i.immediate8() >= 56)
                        || (raw_dst.is_gpr32() && i.immediate8() >= 24)))
        }
        M::Shrx => gpr_is_byte(known_byte, i, 1),
        _ => false,
    }
}

fn wide(reg: PhysReg) -> Register {
    preg_to_reg64(reg).into()
}

impl MachineFacts {
    pub(super) fn at(next: usize) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    fn advance(&mut self, instructions: &[Instruction]) {
        for i in &instructions[self.next..] {
            let Some(Effect { write, flags }) = effect(i) else {
                self.flags = Flags::Unknown;
                self.known_byte = 0;
                self.known_byte_xmm = 0;
                continue;
            };
            if write.is_gpr64() {
                let bit = 1u16 << write.number();
                let dst_was_byte = self.known_byte & bit != 0;
                if next_known_byte(self.known_byte, self.known_byte_xmm, i, dst_was_byte) {
                    self.known_byte |= bit;
                } else {
                    self.known_byte &= !bit;
                }
            } else if write.is_xmm() {
                let bit = 1u32 << write.number();
                let keep = i.mnemonic() == M::Movq
                    && i.op1_kind() == iced_x86::OpKind::Register
                    && ((i.op1_register().is_gpr64()
                        && (self.known_byte & (1u16 << i.op1_register().number())) != 0)
                        || (i.op1_register().is_xmm()
                            && (self.known_byte_xmm & (1u32 << i.op1_register().number())) != 0));
                if keep {
                    self.known_byte_xmm |= bit;
                } else {
                    self.known_byte_xmm &= !bit;
                }
            }
            self.flags = match flags {
                FlagEffect::Preserve => match self.flags {
                    // Even a conditional write may replace the value.
                    Flags::Comparison(_, reg, _) | Flags::Zero(reg) if reg != write => self.flags,
                    _ => Flags::Unknown,
                },
                FlagEffect::Zero(reg) => Flags::Zero(reg),
                FlagEffect::Clobber => Flags::Unknown,
            };
        }
        self.next = instructions.len();
    }

    pub(super) fn zero_above_byte(&self, reg: PhysReg) -> bool {
        self.known_byte & (1 << wide(reg).number()) != 0
    }

    pub(super) fn record_comparison(&mut self, value: VReg, reg: PhysReg, kind: CmpKind) {
        self.flags = Flags::Comparison(value, wide(reg), kind);
    }

    pub(super) fn comparison(&self, value: VReg, reg: PhysReg) -> Option<CmpKind> {
        match self.flags {
            Flags::Comparison(v, r, kind) if v == value && r == wide(reg) => Some(kind),
            _ => None,
        }
    }
}

impl EmitAssembler {
    pub(super) fn machine_facts(&mut self) -> &mut MachineFacts {
        self.facts.advance(self.assembler.instructions());
        &mut self.facts
    }

    pub(super) fn test_zero(&mut self, reg: PhysReg) -> Result<(), IcedError> {
        if matches!(self.machine_facts().flags, Flags::Zero(r) if r == wide(reg)) {
            return Ok(());
        }
        let r = preg_to_reg64(reg);
        self.test(r, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::code_asm::*;

    #[test]
    fn machine_facts_propagates_known_byte_across_setcc_alu_and_xmm() {
        let mut asm = EmitAssembler::new(64).unwrap();
        // Establish known_byte on RAX via movzx r32, byte ptr [rdi]
        asm.movzx(eax, byte_ptr(rdi)).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RAX));
        assert!(!asm.machine_facts().zero_above_byte(PhysReg::RCX));

        // SETcc into AL preserves known_byte on RAX; into CL does not establish it on RCX.
        asm.cmp(rdi, rsi).unwrap();
        asm.sete(al).unwrap();
        asm.sete(cl).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RAX));
        assert!(!asm.machine_facts().zero_above_byte(PhysReg::RCX));

        // MOV / AND / OR / ANDN / SHR / MOVQ XMM propagation
        asm.mov(rdx, rax).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RDX));
        asm.and(rcx, rdx).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RCX));
        asm.andn(r8d, esi, edx).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::R8));
        asm.or(r8d, eax).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::R8));
        asm.shr(r9, 56).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::R9));
        asm.movq(xmm0, rax).unwrap();
        asm.mov(rax, rsi).unwrap();
        assert!(!asm.machine_facts().zero_above_byte(PhysReg::RAX));
        asm.movq(rax, xmm0).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RAX));

        // Memory OR store preserves GPR known_byte facts.
        asm.or(byte_ptr(rdi), al).unwrap();
        assert!(asm.machine_facts().zero_above_byte(PhysReg::RAX));

        // Unknown instruction (call) clears both GPR and XMM facts.
        asm.call(rsi).unwrap();
        assert!(!asm.machine_facts().zero_above_byte(PhysReg::RAX));
        asm.movq(rax, xmm0).unwrap();
        assert!(!asm.machine_facts().zero_above_byte(PhysReg::RAX));
    }
}
