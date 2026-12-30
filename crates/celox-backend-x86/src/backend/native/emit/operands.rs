//! Physical register mapping and memory operand addressing.

use super::*;

// ────────────────────────────────────────────────────────────────
// PhysReg → iced-x86 register mapping
// ────────────────────────────────────────────────────────────────

pub(super) fn preg_to_reg64(preg: PhysReg) -> AsmRegister64 {
    match preg {
        PhysReg::RAX => rax,
        PhysReg::RCX => rcx,
        PhysReg::RDX => rdx,
        PhysReg::RBX => rbx,
        PhysReg::RBP => rbp,
        PhysReg::RSI => rsi,
        PhysReg::RDI => rdi,
        PhysReg::R8 => r8,
        PhysReg::R9 => r9,
        PhysReg::R10 => r10,
        PhysReg::R11 => r11,
        PhysReg::R12 => r12,
        PhysReg::R13 => r13,
        PhysReg::R14 => r14,
        PhysReg::R15 => r15,
    }
}

pub(super) fn x86_vec_to_xmm(register: X86PhysVec) -> AsmRegisterXmm {
    match register.0 {
        0 => xmm0,
        1 => xmm1,
        2 => xmm2,
        3 => xmm3,
        4 => xmm4,
        5 => xmm5,
        6 => xmm6,
        7 => xmm7,
        8 => xmm8,
        9 => xmm9,
        10 => xmm10,
        11 => xmm11,
        12 => xmm12,
        13 => xmm13,
        14 => xmm14,
        15 => xmm15,
        other => panic!("invalid XMM register index {other}"),
    }
}

pub(super) fn preg_to_reg32(preg: PhysReg) -> AsmRegister32 {
    match preg {
        PhysReg::RAX => eax,
        PhysReg::RCX => ecx,
        PhysReg::RDX => edx,
        PhysReg::RBX => ebx,
        PhysReg::RBP => ebp,
        PhysReg::RSI => esi,
        PhysReg::RDI => edi,
        PhysReg::R8 => r8d,
        PhysReg::R9 => r9d,
        PhysReg::R10 => r10d,
        PhysReg::R11 => r11d,
        PhysReg::R12 => r12d,
        PhysReg::R13 => r13d,
        PhysReg::R14 => r14d,
        PhysReg::R15 => r15d,
    }
}

pub(super) fn preg_to_reg16(preg: PhysReg) -> AsmRegister16 {
    match preg {
        PhysReg::RAX => ax,
        PhysReg::RCX => cx,
        PhysReg::RDX => dx,
        PhysReg::RBX => bx,
        PhysReg::RBP => bp,
        PhysReg::RSI => si,
        PhysReg::RDI => di,
        PhysReg::R8 => r8w,
        PhysReg::R9 => r9w,
        PhysReg::R10 => r10w,
        PhysReg::R11 => r11w,
        PhysReg::R12 => r12w,
        PhysReg::R13 => r13w,
        PhysReg::R14 => r14w,
        PhysReg::R15 => r15w,
    }
}

pub(super) fn preg_to_reg8(preg: PhysReg) -> AsmRegister8 {
    match preg {
        PhysReg::RAX => al,
        PhysReg::RCX => cl,
        PhysReg::RDX => dl,
        PhysReg::RBX => bl,
        PhysReg::RBP => bpl,
        PhysReg::RSI => sil,
        PhysReg::RDI => dil,
        PhysReg::R8 => r8b,
        PhysReg::R9 => r9b,
        PhysReg::R10 => r10b,
        PhysReg::R11 => r11b,
        PhysReg::R12 => r12b,
        PhysReg::R13 => r13b,
        PhysReg::R14 => r14b,
        PhysReg::R15 => r15b,
    }
}

// ────────────────────────────────────────────────────────────────
// Helper: resolve VReg to physical register
// ────────────────────────────────────────────────────────────────

pub(super) fn resolve(assignment: &AssignmentMap, vreg: VReg) -> PhysReg {
    assignment
        .get(vreg)
        .unwrap_or_else(|| panic!("VReg {vreg} has no physical register assignment"))
}

pub(super) fn state_base_strategy(context: &EmissionContext) -> StateBaseStrategy {
    context.state_base
}

fn physical_offset(context: &EmissionContext, base: BaseReg, offset: i32) -> i32 {
    match base {
        BaseReg::SimState => offset,
        BaseReg::StackFrame => context
            .spill_base
            .checked_add(offset)
            .expect("verified stack offset fits native arena displacement"),
    }
}

/// The frame register and the offset into the frame that state offset
/// `offset` addresses, when it lies in a function unit's frame window.
fn frame_operand(
    context: &EmissionContext,
    base: BaseReg,
    offset: i32,
) -> Option<(AsmRegister64, i32)> {
    let (window, register) = context.frame?;
    if base != BaseReg::SimState {
        return None;
    }
    Some((register, window.frame_offset(offset)?))
}

/// `[base + offset]` of the function's arena: in the state after the
/// simulation state, or on the machine stack in a function unit.
pub(super) fn arena_operand(context: &EmissionContext, offset: i32) -> AsmMemoryOperand {
    if context.frame.is_some() {
        return rsp + offset;
    }
    match state_base_strategy(context) {
        StateBaseStrategy::Fs => ptr(offset).fs(),
        StateBaseStrategy::Gs => ptr(offset).gs(),
        StateBaseStrategy::Rbp | StateBaseStrategy::RbpGs => rbp + offset,
    }
}

pub(super) fn mem_operand(
    context: &EmissionContext,
    base: BaseReg,
    offset: i32,
) -> AsmMemoryOperand {
    if let Some((register, offset)) = frame_operand(context, base, offset) {
        return register + offset;
    }
    let offset = physical_offset(context, base, offset);
    if base == BaseReg::StackFrame {
        return arena_operand(context, offset);
    }
    match state_base_strategy(context) {
        StateBaseStrategy::Fs => ptr(offset).fs(),
        StateBaseStrategy::Gs => ptr(offset).gs(),
        StateBaseStrategy::Rbp | StateBaseStrategy::RbpGs => rbp + offset,
    }
}

/// Memory operand for flag compares (`cmp [mem], 0`) and read-modify-write
/// flag updates (`or`/`and [mem], ...`).
///
/// Under `RbpGs`, dense settle-flag updates and guards stay on `gs:` rather
/// than sharing `[rbp + disp32]` with ordinary state accesses, avoiding Zen 5
/// memory-disambiguation redirects on packed 1-byte flag regions.
pub(super) fn mem_operand_flag_access(
    context: &EmissionContext,
    base: BaseReg,
    offset: i32,
) -> AsmMemoryOperand {
    if let Some((register, offset)) = frame_operand(context, base, offset) {
        return register + offset;
    }
    let offset = physical_offset(context, base, offset);
    if base == BaseReg::StackFrame {
        return arena_operand(context, offset);
    }
    match state_base_strategy(context) {
        StateBaseStrategy::Fs => ptr(offset).fs(),
        StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => ptr(offset).gs(),
        StateBaseStrategy::Rbp => rbp + offset,
    }
}

fn scratch_offset(context: &EmissionContext, slot: usize) -> i32 {
    context
        .scratch_base
        .checked_add(i32::try_from(slot * 8).expect("scratch slot offset"))
        .expect("scratch slot displacement")
}

pub(super) fn scratch_operand(context: &EmissionContext, slot: usize) -> AsmMemoryOperand {
    arena_operand(context, scratch_offset(context, slot))
}

pub(super) fn mem_operand_indexed(
    context: &EmissionContext,
    base: BaseReg,
    offset: i32,
    index: AsmRegister64,
    scale: u8,
) -> AsmMemoryOperand {
    if let Some((register, offset)) = frame_operand(context, base, offset) {
        return match scale {
            1 => register + index + offset,
            2 => register + index * 2 + offset,
            4 => register + index * 4 + offset,
            8 => register + index * 8 + offset,
            _ => unreachable!("invalid indexed-memory scale {scale}"),
        };
    }
    let offset = physical_offset(context, base, offset);
    match (state_base_strategy(context), scale) {
        (StateBaseStrategy::Fs, 1) => ptr(index + offset).fs(),
        (StateBaseStrategy::Fs, 2) => ptr(index * 2 + offset).fs(),
        (StateBaseStrategy::Fs, 4) => ptr(index * 4 + offset).fs(),
        (StateBaseStrategy::Fs, 8) => ptr(index * 8 + offset).fs(),
        (StateBaseStrategy::Gs | StateBaseStrategy::RbpGs, 1) => ptr(index + offset).gs(),
        (StateBaseStrategy::Gs | StateBaseStrategy::RbpGs, 2) => ptr(index * 2 + offset).gs(),
        (StateBaseStrategy::Gs | StateBaseStrategy::RbpGs, 4) => ptr(index * 4 + offset).gs(),
        (StateBaseStrategy::Gs | StateBaseStrategy::RbpGs, 8) => ptr(index * 8 + offset).gs(),
        (StateBaseStrategy::Rbp, 1) => rbp + index + offset,
        (StateBaseStrategy::Rbp, 2) => rbp + index * 2 + offset,
        (StateBaseStrategy::Rbp, 4) => rbp + index * 4 + offset,
        (StateBaseStrategy::Rbp, 8) => rbp + index * 8 + offset,
        _ => unreachable!("invalid indexed-memory scale {scale}"),
    }
}

pub(super) fn emit_state_base(
    asm: &mut EmitAssembler,
    destination: AsmRegister64,
) -> Result<(), IcedError> {
    let context = asm.context;
    match state_base_strategy(&context) {
        StateBaseStrategy::Fs => asm.rdfsbase(destination),
        StateBaseStrategy::Gs => asm.rdgsbase(destination),
        StateBaseStrategy::Rbp | StateBaseStrategy::RbpGs => asm.mov(destination, rbp),
    }
}

/// Load into `destination` the address of state offset `offset`: one the
/// frame register addresses when the offset lies in a function unit's frame
/// window, as [`mem_operand`] addresses it, otherwise one from the state
/// base.
pub(super) fn emit_state_address(
    asm: &mut EmitAssembler,
    destination: AsmRegister64,
    offset: i32,
) -> Result<(), IcedError> {
    let context = asm.context;
    if let Some((frame, offset)) = frame_operand(&context, BaseReg::SimState, offset) {
        return asm.lea(destination, frame + offset);
    }
    if state_base_strategy(&context).uses_rbp_base() {
        return if offset == 0 {
            asm.mov(destination, rbp)
        } else {
            asm.lea(destination, rbp + offset)
        };
    }
    emit_state_base(asm, destination)?;
    if offset != 0 {
        asm.add(destination, offset)?;
    }
    Ok(())
}

pub(super) fn mem_operand_ptr(ptr: AsmRegister64, offset: i32) -> AsmMemoryOperand {
    ptr + offset
}

pub(super) fn mem_operand_ptr_indexed(
    ptr: AsmRegister64,
    offset: i32,
    index: AsmRegister64,
) -> AsmMemoryOperand {
    ptr + index + offset
}
