//! Speculative two-state fast path + cold four-state slow path emission.
//!
//! Emits a compact entry stub that checks all accessed four-state mask bytes
//! (and any required monotonic 1-bit guards such as `comb_fired == 1`) before
//! entering the fast path's prologue. On zero (all inputs and destinations
//! known), execution falls straight through into the pure two-state function
//! (`fast`). On non-zero, a single `jnz rel32` tail-jumps over `fast` into the
//! out-of-line four-state function (`slow`) with untouched ABI registers and
//! stack pointer.

use iced_x86::code_asm::*;

use super::pipeline::{AllocatedFunction, ImageEmission};
use super::{ChainedEmitError, EmitError, EmitInputError, EmitResult, NativeFunctionTrace};
use crate::native::features::StateBaseStrategy;

/// Contiguous byte range in the state image whose mask bytes must all be zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskCheckRange {
    pub start: i32,
    pub len: usize,
}

/// Single 1-bit two-state flag in `STABLE_REGION` that must equal `expected` (0 or 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolCheck {
    pub offset: i32,
    pub bit: u8,
    pub expected: u8,
}

/// Contiguous byte range in `settle_flags` whose bytes being all-zero permits
/// returning immediately without running either fast or slow path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagGateRange {
    pub start: i32,
    pub len: usize,
}

/// Runtime entry guard protecting a speculative two-state fast path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DualPathGuard {
    pub flag_gates: Vec<FlagGateRange>,
    pub mask_ranges: Vec<MaskCheckRange>,
    pub bool_checks: Vec<BoolCheck>,
}

#[derive(Clone, Copy)]
enum StubBase {
    Rdi,
    Rbp,
    Fs,
    Gs,
}

impl StubBase {
    fn for_entry(region_entry: bool, strategy: StateBaseStrategy) -> Self {
        if !region_entry {
            // Before `emit_prologue`, the SysV ABI passes the simulation state
            // pointer in RDI regardless of the internal state base strategy.
            Self::Rdi
        } else {
            match strategy {
                StateBaseStrategy::Rbp | StateBaseStrategy::RbpGs => Self::Rbp,
                StateBaseStrategy::Fs => Self::Fs,
                StateBaseStrategy::Gs => Self::Gs,
            }
        }
    }

    fn mem(self, offset: i32) -> AsmMemoryOperand {
        match self {
            Self::Rdi => rdi + offset,
            Self::Rbp => rbp + offset,
            Self::Fs => ptr(offset).fs(),
            Self::Gs => ptr(offset).gs(),
        }
    }
}

fn emit_or_range(
    asm: &mut CodeAssembler,
    start: i32,
    len: usize,
    base: StubBase,
) -> Result<(), iced_x86::IcedError> {
    let mut done = 0usize;
    while done < len {
        let off = start + done as i32;
        let rem = len - done;
        if rem >= 8 {
            asm.or(rax, qword_ptr(base.mem(off)))?;
            done += 8;
        } else if rem >= 4 {
            // Never `or eax, dword ptr [...]`: 32-bit writes zero upper 32 bits of rax.
            asm.mov(edx, dword_ptr(base.mem(off)))?;
            asm.or(rax, rdx)?;
            done += 4;
        } else if rem >= 2 {
            asm.movzx(edx, word_ptr(base.mem(off)))?;
            asm.or(rax, rdx)?;
            done += 2;
        } else {
            asm.movzx(edx, byte_ptr(base.mem(off)))?;
            asm.or(rax, rdx)?;
            done += 1;
        }
    }
    Ok(())
}

/// Emit `fast` (two-state) and `slow` (four-state) into one position-independent
/// machine-code image fronted by `guard`.
pub fn emit_dual_path_image(
    fast: AllocatedFunction,
    slow: AllocatedFunction,
    guard: &DualPathGuard,
    arena_base: Option<usize>,
    trace: Option<&mut NativeFunctionTrace>,
    is_cancelled: impl Fn() -> bool,
) -> Result<ImageEmission, ChainedEmitError> {
    let region_entry = fast.region_entry();
    let dual_entry = fast.dual_entry();
    debug_assert_eq!(region_entry, slow.region_entry());
    debug_assert_eq!(dual_entry, slow.dual_entry());
    debug_assert_eq!(fast.tick_loop(), slow.tick_loop());
    debug_assert!(!fast.tick_loop() || guard.flag_gates.is_empty());
    let state_base = fast.target_features().state_base();
    let stub_base = StubBase::for_entry(region_entry, state_base);
    // Emit fast and slow as plain regions when wrapping the whole dual-path
    // image in one shared host C-ABI trampoline below.
    let (fast, slow) = if dual_entry {
        (fast.into_region(), slow.into_region())
    } else {
        (fast, slow)
    };

    let fast_emitted = fast.emit_for_image(arena_base, None, &is_cancelled)?;
    let slow_emitted = slow.emit_for_image(arena_base, trace, &is_cancelled)?;

    let mut asm = CodeAssembler::new(64).map_err(EmitError::from)?;
    if !guard.flag_gates.is_empty() {
        asm.xor(eax, eax).map_err(EmitError::from)?;
        for gate in &guard.flag_gates {
            emit_or_range(&mut asm, gate.start, gate.len, stub_base).map_err(EmitError::from)?;
        }
        let mut check_masks = asm.create_label();
        asm.test(rax, rax).map_err(EmitError::from)?;
        asm.jnz(check_masks).map_err(EmitError::from)?;
        // Return 0 immediately (rax is already 0) before touching any frame/callee-saved regs.
        asm.ret().map_err(EmitError::from)?;
        asm.set_label(&mut check_masks).map_err(EmitError::from)?;
    }

    asm.xor(eax, eax).map_err(EmitError::from)?;
    for range in &guard.mask_ranges {
        emit_or_range(&mut asm, range.start, range.len, stub_base).map_err(EmitError::from)?;
    }
    for check in &guard.bool_checks {
        asm.movzx(edx, byte_ptr(stub_base.mem(check.offset)))
            .map_err(EmitError::from)?;
        if check.bit != 0 {
            asm.shr(edx, u32::from(check.bit))
                .map_err(EmitError::from)?;
        }
        asm.and(edx, 1).map_err(EmitError::from)?;
        if check.expected != 0 {
            asm.xor(edx, 1).map_err(EmitError::from)?;
        }
        asm.or(rax, rdx).map_err(EmitError::from)?;
    }
    asm.test(rax, rax).map_err(EmitError::from)?;
    let mut stub = asm.assemble(0).map_err(EmitError::from)?;

    // Append `jnz rel32` (0F 85 <rel32>) directly before `fast` so fallthrough
    // enters `fast` at offset 0 and taken jumps to `slow` at 16-byte alignment.
    let fast_start = stub.len() + 6;
    let fast_code = &fast_emitted.native.code;
    let slow_code = &slow_emitted.native.code;
    let slow_start = (fast_start + fast_code.len()).next_multiple_of(16);
    let rel32 = i32::try_from(slow_start - fast_start).map_err(|_| {
        EmitError::from(EmitInputError::new(
            "EMIT.DUAL_PATH_RANGE",
            None,
            None,
            None,
            "fast path exceeds 32-bit relative jump range",
        ))
    })?;
    stub.extend_from_slice(&[0x0F, 0x85]);
    stub.extend_from_slice(&rel32.to_le_bytes());
    debug_assert_eq!(stub.len(), fast_start);

    let mut code = Vec::with_capacity(slow_start + slow_code.len());
    code.extend_from_slice(&stub);
    code.extend_from_slice(fast_code);
    code.resize(slow_start, 0xCC);
    code.extend_from_slice(slow_code);

    let mut block_offsets = Vec::with_capacity(fast_emitted.native.block_offsets.len() + 1);
    for &(bid, off) in &fast_emitted.native.block_offsets {
        block_offsets.push((bid, off + fast_start as u64));
    }
    block_offsets.push((super::super::mir::BlockId(u32::MAX), slow_start as u64));

    let required_state_size = fast_emitted
        .required_state_size
        .max(slow_emitted.required_state_size);
    let native_required_state_size = fast_emitted
        .native
        .required_state_size
        .max(slow_emitted.native.required_state_size);
    let frame_size = fast_emitted
        .native
        .frame_size
        .max(slow_emitted.native.frame_size);
    let required_image_features =
        fast_emitted.native.required_image_features | slow_emitted.native.required_image_features;

    let mut native = EmitResult {
        code,
        text_size: slow_start + slow_emitted.native.text_size,
        hot_text_size: fast_emitted.native.text_size,
        frame_size,
        required_state_size: native_required_state_size,
        block_offsets,
        required_image_features,
        region_entry_offset: None,
    };
    if dual_entry {
        native = super::prepend_host_entry_trampoline(native, state_base)?;
    }

    Ok(ImageEmission {
        required_state_size,
        native,
    })
}
