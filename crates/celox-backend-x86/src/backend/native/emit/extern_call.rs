//! Calls to image-local regions and host ABI entries.
//!
//! Regions share the owning entry's state base and pinned XMM registers.
//! An ABI call restores the host segment base for thread-local storage,
//! aligns the stack, and reinstalls the simulation state on return.
//!
//! `CallExtern` clobbers the C caller-saved GPRs and RBX, which holds the state
//! pointer during the call, so the allocator keeps values live across the call
//! in the other callee-saved GPRs or their homes. No vector value or cached
//! spill slot lives across the call either; only the XMMs pinned for the whole
//! function (stashed GPRs, the segment base, the tick count) are saved, and
//! only where the C ABI does not preserve them. Generated code uses only
//! 128-bit vector instructions, which never leave the upper YMM halves dirty,
//! so the call needs no `vzeroupper`.

use super::operands::{arena_operand, state_base_strategy};
use super::*;

/// Where the caller's FS/GS base is kept while generated code borrows it.
#[derive(Clone, Copy, Debug)]
pub(super) enum CallerSegment {
    /// The state base is RBP; no segment base is borrowed.
    None,
    /// The low qword of XMM15.
    Xmm15,
    /// A qword at this state-relative arena offset.
    Arena(i32),
}

/// XMM registers a C function preserves: XMM6-XMM15 on Windows, none in the
/// System V ABI.
const C_PRESERVED_XMMS: u16 = if cfg!(target_os = "windows") {
    0xffc0
} else {
    0
};

/// Set up the extern calls of the function being emitted. Bit `n` of
/// `pinned_xmms` marks XMMn as holding a value for the whole function.
pub(super) fn set_call_area(
    asm: &mut EmitAssembler,
    call_area: Option<i32>,
    caller_segment: CallerSegment,
    pinned_xmms: u16,
) {
    asm.context.call_area = call_area;
    asm.context.caller_segment = caller_segment;
    asm.context.pinned_xmms = pinned_xmms;
}

/// The XMM registers a call must save: pinned ones the callee may change.
fn saved_xmms(context: &EmissionContext, native_kernel: bool) -> impl Iterator<Item = usize> {
    // Generated x86 functions use SysV on every host, including Windows.
    let preserved = if native_kernel { 0 } else { C_PRESERVED_XMMS };
    let saved = context.pinned_xmms & !preserved;
    (0..16).filter(move |index| saved & (1 << index) != 0)
}

fn call_area(context: &EmissionContext) -> i32 {
    context
        .call_area
        .expect("a function with extern calls has an extern call area")
}

fn xmm_register(index: usize) -> AsmRegisterXmm {
    [
        xmm0, xmm1, xmm2, xmm3, xmm4, xmm5, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13,
        xmm14, xmm15,
    ][index]
}

/// `[arena + call area + 8 * slot]` for an argument or the result.
pub(super) fn call_slot(context: &EmissionContext, slot: i32) -> AsmMemoryOperand {
    arena_operand(context, call_area(context) + 8 * slot)
}

pub(super) fn emit_extern_arg(
    asm: &mut EmitAssembler,
    index: u8,
    src: AsmRegister64,
) -> Result<(), IcedError> {
    let context = asm.context;
    asm.mov(qword_ptr(call_slot(&context, i32::from(index))), src)
}

pub(super) fn emit_extern_result(
    asm: &mut EmitAssembler,
    dst: AsmRegister64,
) -> Result<(), IcedError> {
    let context = asm.context;
    asm.mov(dst, qword_ptr(call_slot(&context, CALL_AREA_RESULT / 8)))
}

/// Enter a region without re-establishing the state base or stashing host
/// registers. The return address is the continuation, RAX is the exit status.
pub(super) fn emit_region_call(asm: &mut EmitAssembler, slot: u32) -> Result<(), IcedError> {
    let context = asm.context;
    let tick_segment = match context.caller_segment {
        CallerSegment::Arena(offset) => Some(offset),
        _ => None,
    };
    if let Some(offset) = tick_segment {
        asm.movq(
            qword_ptr(call_slot(&context, CALL_AREA_XMM_SAVE / 8 + 15)),
            xmm15,
        )?;
        asm.movq(
            xmm15,
            qword_ptr(mem_operand(&context, BaseReg::SimState, offset)),
        )?;
    }
    if let Some((_, frame)) = context.frame {
        asm.mov(
            qword_ptr(call_slot(&context, CALL_AREA_XMM_SAVE / 8)),
            frame,
        )?;
    }
    asm.mov(
        rax,
        qword_ptr(mem_operand(
            &context,
            BaseReg::SimState,
            celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET as i32,
        )),
    )?;
    let displacement = i32::try_from(u64::from(slot) * 8).expect("region table index");
    asm.call(qword_ptr(rax + displacement))?;
    if tick_segment.is_some() {
        asm.movq(
            xmm15,
            qword_ptr(call_slot(&context, CALL_AREA_XMM_SAVE / 8 + 15)),
        )?;
    }
    if let Some((_, frame)) = context.frame {
        asm.mov(
            frame,
            qword_ptr(call_slot(&context, CALL_AREA_XMM_SAVE / 8)),
        )?;
    }
    Ok(())
}

pub(super) fn emit_call_extern(
    asm: &mut EmitAssembler,
    func: u32,
    arg_count: u8,
) -> Result<(), IcedError> {
    let context = asm.context;
    let area = call_area(&context);
    let strategy = state_base_strategy(&context);
    let function = celox_sir::extern_abi::native_function_slot(func);
    // Generated callees: another kernel, or a function unit, which also
    // takes the address of its frame after the state pointer.
    let kernel = celox_sir::extern_abi::native_kernel_index(func).or(function);
    // The call area: in the state, reached from RBX, or on the machine stack
    // in a function unit, reached from RSP, which moves by `adjust` while the
    // call's own frame is pushed.
    let stack_area = context.frame.is_some();
    let area_at = |offset: i32, adjust: i32| -> AsmMemoryOperand {
        if stack_area {
            rsp + (area + offset + adjust)
        } else {
            rbx + (area + offset)
        }
    };

    // RBX is callee-saved in every C ABI and free here: it holds the state
    // pointer while the segment base belongs to C code.
    emit_state_base(asm, rbx)?;
    for index in saved_xmms(&context, kernel.is_some()) {
        asm.movq(
            qword_ptr(area_at(CALL_AREA_XMM_SAVE + 8 * index as i32, 0)),
            xmm_register(index),
        )?;
    }
    match asm.context.caller_segment {
        CallerSegment::None => {}
        CallerSegment::Xmm15 => asm.movq(rax, xmm15)?,
        CallerSegment::Arena(offset) => asm.mov(rax, qword_ptr(rbx + offset))?,
    }
    match strategy {
        StateBaseStrategy::Fs => asm.wrfsbase(rax)?,
        StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => asm.wrgsbase(rax)?,
        StateBaseStrategy::Rbp => {}
    }

    let (registers, shadow): (&[AsmRegister64], i32) =
        if cfg!(target_os = "windows") && kernel.is_none() {
            (&[rcx, rdx, r8, r9], 32)
        } else {
            (&[rdi, rsi, rdx, rcx, r8, r9], 0)
        };
    // The heap helper takes the state pointer before the staged arguments.
    let heap = celox_sir::extern_abi::is_heap_helper(func);
    let leading = usize::from(heap || kernel.is_some());
    let arg_count = usize::from(arg_count) + leading;
    let stack_args = arg_count.saturating_sub(registers.len()) as i32;
    // Entries with a stack arena or outgoing region calls already aligned RSP.
    // All other entries still have RSP = 8 (mod 16) from their caller.
    let misalignment = if stack_area || context.align_region_calls {
        0
    } else {
        8
    };
    let frame = ((shadow + 8 * stack_args + 15) & !15) + misalignment;
    if frame != 0 {
        asm.sub(rsp, frame)?;
    }
    // C argument `position` comes from call-area slot `position - leading`.
    for position in registers.len()..arg_count {
        let slot = (position - leading) as i32;
        asm.mov(rax, qword_ptr(area_at(8 * slot, frame)))?;
        asm.mov(
            qword_ptr(rsp + (shadow + 8 * (position - registers.len()) as i32)),
            rax,
        )?;
    }
    for (position, &register) in registers.iter().enumerate().take(arg_count) {
        if position < leading {
            asm.mov(register, rbx)?;
        } else {
            let slot = (position - leading) as i32;
            asm.mov(register, qword_ptr(area_at(8 * slot, frame)))?;
        }
    }
    if function.is_some() {
        // The argument is the frame's offset into the call stack; the callee
        // takes the frame's address.
        let stack = context
            .call_stack
            .expect("a function that calls function units has a call stack");
        let base = i32::try_from(stack.base_offset).expect("the call stack fits i32");
        asm.lea(rsi, ptr(rbx + rsi + base))?;
    }
    asm.mov(
        rax,
        qword_ptr(rbx + celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET as i32),
    )?;
    let offset = if func == celox_sir::float::FLOAT_HELPER_ID {
        -8
    } else if heap {
        -16
    } else {
        i32::try_from(u64::from(kernel.unwrap_or(func)) * 8).expect("extern function index")
    };
    asm.mov(rax, qword_ptr(rax + offset))?;
    asm.call(rax)?;
    if frame != 0 {
        asm.add(rsp, frame)?;
    }
    asm.mov(qword_ptr(area_at(CALL_AREA_RESULT, 0)), rax)?;

    match strategy {
        StateBaseStrategy::Fs => asm.wrfsbase(rbx)?,
        StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => asm.wrgsbase(rbx)?,
        StateBaseStrategy::Rbp => {}
    }
    for index in saved_xmms(&context, kernel.is_some()) {
        asm.movq(
            xmm_register(index),
            qword_ptr(area_at(CALL_AREA_XMM_SAVE + 8 * index as i32, 0)),
        )?;
    }
    Ok(())
}

/// Guard the call of a function unit whose frame is `frame_size` bytes: trap
/// at `trap` when the frame, whose offset into the call stack is call-area
/// argument 0, does not fit in the stack or the calls already nest
/// `MAX_CALL_DEPTH` deep, and otherwise enter one call deeper.
pub(super) fn emit_call_guard(
    asm: &mut EmitAssembler,
    frame_size: usize,
    trap: CodeLabel,
) -> Result<(), IcedError> {
    let context = asm.context;
    let stack = context
        .call_stack
        .expect("a function that calls function units has a call stack");
    match stack.size.checked_sub(frame_size) {
        Some(limit) => {
            let limit = i32::try_from(limit).expect("the call stack fits i32");
            asm.cmp(qword_ptr(call_slot(&context, 0)), limit)?;
            asm.ja(trap)?;
        }
        None => asm.jmp(trap)?,
    }
    let depth = mem_operand(
        &context,
        BaseReg::SimState,
        i32::try_from(stack.depth_offset).expect("the call depth fits i32"),
    );
    let max_depth = i32::try_from(celox_sir::MAX_CALL_DEPTH).expect("the depth limit fits i32");
    asm.cmp(qword_ptr(depth), max_depth)?;
    asm.jae(trap)?;
    asm.add(qword_ptr(depth), 1)?;
    Ok(())
}

/// Return to the call depth before a function unit's guard, after its call
/// returned with any status.
pub(super) fn emit_call_return(asm: &mut EmitAssembler) -> Result<(), IcedError> {
    let context = asm.context;
    let stack = context
        .call_stack
        .expect("a function that calls function units has a call stack");
    let depth = mem_operand(
        &context,
        BaseReg::SimState,
        i32::try_from(stack.depth_offset).expect("the call depth fits i32"),
    );
    asm.sub(qword_ptr(depth), 1)
}
