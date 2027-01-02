//! x86-64 code emission: MIR + physical register assignment → machine code.
//!
//! Uses iced-x86's EmitAssembler for instruction encoding.
//! ABI: System V AMD64 at the external boundary. On Linux x86-64 hosts with
//! FSGSBASE, generated code caches the simulation-state pointer in `RBP` for
//! direct loads/stores/arena accesses and borrows `GS.base` for flag and
//! indexed operands. Other hosts reserve `RBP` as the sole state base.
//! Function signature: `fn(unified_mem: *mut u8) -> i64`
//!
//! This module owns the emission context, public result/error types, and function
//! assembly. Child modules handle instruction encoding, operand forms, control
//! flow, memory operations, the compilation pipeline, and diagnostic logging.

mod arithmetic;
mod control_flow;
mod diagnostics;
mod dual_path;
mod extern_call;
mod facts;
mod floating;
mod folded_operands;
mod frame;
mod instruction;
mod memory;
mod operands;
mod packed_compare;
mod pipeline;
#[cfg(test)]
#[path = "../../../../../conformance/optimizer/x86_predicates.rs"]
mod predicate_proofs;
mod predicates;
mod settle_layout;
mod simd;

pub use crate::native::function_unit::{place_frame_slots, remove_frame_slots};
use arithmetic::{
    BinOp, DivOp, ShiftOp, emit_and_imm, emit_and_memory_imm, emit_binop_memory, emit_binop_rr,
    emit_cmp_imm_select, emit_cmp_select, emit_divrem, emit_guarded_cmp_select, emit_inverse_jcc,
    emit_inverse_setcc, emit_jcc, emit_or_imm64, emit_select_memory, emit_setcc, emit_shift,
    emit_xor_imm64,
};
use control_flow::{
    BlockLabels, EmittedBranchCondition, branch_label, emission_block_order, emit_branch_predicate,
    emit_branch_with_edge_copies, emit_parallel_copy_plan, instruction_emits_no_code,
};
use diagnostics::{
    dump_native_block_context, log_mir_block_stats, log_mir_stats, log_sir_width_stats,
    mir_inst_count,
};
pub use dual_path::{
    BoolCheck, DualPathGuard, FlagGateRange, MaskCheckRange, emit_dual_path_image,
};
use folded_operands::{count_vreg_uses, try_emit_load_fold, try_emit_not_and_fold};
use frame::{emit_epilogue, emit_prologue};
use instruction::emit_inst;
use memory::{
    emit_mem_copy, emit_mem_fill, emit_sparse_commit, emit_sparse_commit_worklist,
    emit_sparse_inline_commits,
};
use operands::{
    emit_state_address, emit_state_base, mem_operand, mem_operand_flag_access, mem_operand_indexed,
    mem_operand_ptr, mem_operand_ptr_indexed, preg_to_reg8, preg_to_reg16, preg_to_reg32,
    preg_to_reg64, resolve, scratch_operand, x86_vec_to_xmm,
};
use packed_compare::{emit_packed_byte_affine_compare, emit_packed_lane_compare};
pub use pipeline::{
    AllocatedFunction, ImageEmission, allocate_owned_prepared_eu,
    allocate_owned_prepared_eu_with_pgo, emit_owned_prepared_eu, emit_prepared_eu,
};
use simd::emit_simd;

use std::fmt;

use iced_x86::BlockEncoderOptions;
use iced_x86::code_asm::*;

use celox_analysis::cfg::ForwardControlFlowGraph;

use crate::native::features::{StateBaseStrategy, VariableShiftEncoding};
use crate::native::mir::*;
use crate::native::regalloc::assignment::{
    AssignmentMap, PhysReg, PhysRegSet, X86PhysVec, X86VectorLocation, clobbers,
};
use crate::native::ssa_destroy::{
    EdgeCopyPlan, ParallelCopyDestination, ParallelCopyOperation, ParallelCopySource,
    SsaDestructionPlan,
};
use crate::{
    HashMap, HashSet, STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET,
    STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET,
};
use celox_state_layout::STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET;

pub use crate::native::ssa_destroy::SsaDestructionError;

// ────────────────────────────────────────────────────────────────
// Memory operand helpers
// ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct NativeArenaLayout {
    spill_base: i32,
    scratch_base: i32,
    scratch_size: i32,
    loop_gpr_save_base: Option<i32>,
    loop_segment_save: Option<i32>,
    loop_xmm15_save: Option<i32>,
    /// Arguments, result and vector-register save area of extern calls,
    /// present when the function calls an extern function.
    call_area: Option<i32>,
    total_size: u32,
    callee_saved: Vec<PhysReg>,
}

/// Offset of the result slot in the extern call area, after the argument
/// slots.
pub(super) const CALL_AREA_RESULT: i32 = celox_sir::MAX_EXTERN_CALL_ARGUMENTS as i32 * 8;
/// Offset of the save area for the low qwords of XMM0-XMM15 in the extern
/// call area.
pub(super) const CALL_AREA_XMM_SAVE: i32 = CALL_AREA_RESULT + 8;
const CALL_AREA_SIZE: usize = CALL_AREA_XMM_SAVE as usize + 16 * 8;

impl NativeArenaLayout {
    pub(super) fn required_state_size(
        func: &MFunction,
        assignment: &AssignmentMap,
        state_size: usize,
        spill_frame_size: u32,
        tick_loop: bool,
    ) -> Result<u32, EmitInputError> {
        let frame_register = crate::native::regalloc::assignment::frame_register(func);
        if frame_register.is_some() {
            return u32::try_from(state_size).map_err(|_| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "simulation-state size exceeds u32",
                )
            });
        }
        let state_base = func.target_features.state_base();
        let arena = Self::build(
            func,
            assignment,
            state_size,
            spill_frame_size,
            state_base,
            tick_loop,
        )?;
        Ok(arena.total_size)
    }

    fn build(
        func: &MFunction,
        assignment: &AssignmentMap,
        state_size: usize,
        spill_frame_size: u32,
        state_base: StateBaseStrategy,
        tick_loop: bool,
    ) -> Result<Self, EmitInputError> {
        fn align16(value: usize) -> Option<usize> {
            value.checked_add(15).map(|value| value & !15)
        }

        let spill_base = align16(state_size).ok_or_else(|| {
            EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "simulation-state size overflows native arena layout",
            )
        })?;
        let scratch_base = align16(
            spill_base
                .checked_add(spill_frame_size as usize)
                .ok_or_else(|| {
                    EmitInputError::new(
                        "EMIT.NATIVE_ARENA_RANGE",
                        None,
                        None,
                        None,
                        "spill frame overflows native arena layout",
                    )
                })?,
        )
        .ok_or_else(|| {
            EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "spill-frame alignment overflows native arena layout",
            )
        })?;
        // Four qwords cover the largest fixed-register save set used by one
        // inline memory pseudo. The same instruction-local area is reused by
        // div/shift and parallel-copy cycle breaking.
        let scratch_size = align16(4usize * 8).ok_or_else(|| {
            EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "instruction scratch area overflows native arena layout",
            )
        })?;
        let callee_saved = used_callee_saved(func, assignment, state_base.uses_rbp_base());
        let loop_save_base = scratch_base.checked_add(scratch_size).ok_or_else(|| {
            EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "native arena size overflows",
            )
        })?;
        let loop_segment_save = loop_save_base
            .checked_add(callee_saved.len().checked_mul(8).ok_or_else(|| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "native loop GPR save area overflows",
                )
            })?)
            .ok_or_else(|| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "native loop segment save area overflows",
                )
            })?;
        let loop_xmm15_save = loop_segment_save.checked_add(8).ok_or_else(|| {
            EmitInputError::new(
                "EMIT.NATIVE_ARENA_RANGE",
                None,
                None,
                None,
                "native loop XMM15 save area overflows",
            )
        })?;
        let overflow = |what: &'static str| {
            EmitInputError::new("EMIT.NATIVE_ARENA_RANGE", None, None, None, what)
        };
        let loop_save_size = usize::from(tick_loop)
            * (8 + callee_saved
                .len()
                .checked_mul(8)
                .ok_or_else(|| overflow("native loop save area overflows"))?
                + usize::from(cfg!(target_os = "windows")) * 16);
        let loop_save_end = align16(
            loop_save_base
                .checked_add(loop_save_size)
                .ok_or_else(|| overflow("native loop save area overflows"))?,
        )
        .ok_or_else(|| overflow("native arena alignment overflows"))?;
        let calls_extern = func
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .any(|inst| matches!(inst, MInst::CallExtern { .. }));
        let total_size = loop_save_end
            .checked_add(usize::from(calls_extern) * CALL_AREA_SIZE)
            .ok_or_else(|| overflow("native extern call area overflows"))?;

        let to_i32 = |value: usize, what: &'static str| {
            i32::try_from(value).map_err(|_| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    format!("{what} exceeds signed 32-bit x86 displacement"),
                )
            })
        };
        Ok(Self {
            spill_base: to_i32(spill_base, "spill base")?,
            scratch_base: to_i32(scratch_base, "scratch base")?,
            scratch_size: to_i32(scratch_size, "scratch size")?,
            loop_gpr_save_base: tick_loop
                .then(|| to_i32(loop_save_base, "native loop GPR save base"))
                .transpose()?,
            loop_segment_save: tick_loop
                .then(|| to_i32(loop_segment_save, "native loop segment save"))
                .transpose()?,
            loop_xmm15_save: (tick_loop && cfg!(target_os = "windows"))
                .then(|| to_i32(loop_xmm15_save, "native loop XMM15 save"))
                .transpose()?,
            call_area: calls_extern
                .then(|| to_i32(loop_save_end, "native extern call area"))
                .transpose()?,
            total_size: u32::try_from(total_size).map_err(|_| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "native arena size exceeds u32",
                )
            })?,
            callee_saved,
        })
    }
}

fn saved_gpr_xmm(index: usize) -> AsmRegisterXmm {
    match index {
        0 => xmm9,
        1 => xmm10,
        2 => xmm11,
        3 => xmm12,
        4 => xmm13,
        5 => xmm14,
        _ => unreachable!("x86-64 has at most six allocatable callee-saved GPRs"),
    }
}

/// A post-allocation cache for the hottest ordinary qword spill slots.
///
/// Explicit vector values and this scalar-home cache share one physical XMM
/// inventory. Vector assignment owns registers first; the cache may use only
/// registers which remain unassigned and are not clobbered by any pseudo in
/// the body. A native tick loop can use XMM0..XMM14. Standalone functions keep
/// XMM9..XMM14 for ABI-boundary GPR saves.
#[derive(Debug, Clone, Copy, Default)]
struct SpillRegisterCache {
    entries: [Option<(i32, X86PhysVec)>; 15],
}

impl SpillRegisterCache {
    fn register(self, offset: i32) -> Option<AsmRegisterXmm> {
        self.entries
            .iter()
            .flatten()
            .find_map(|&(candidate, register)| {
                (candidate == offset).then(|| x86_vec_to_xmm(register))
            })
    }
}

fn ranges_overlap(left_offset: i32, left_size: u32, right_offset: i32, right_size: u32) -> bool {
    let left_start = i64::from(left_offset);
    let left_end = left_start + i64::from(left_size);
    let right_start = i64::from(right_offset);
    let right_end = right_start + i64::from(right_size);
    left_start < right_end && right_start < left_end
}

fn select_spill_register_cache(
    func: &MFunction,
    plan: &SsaDestructionPlan,
    assignment: &AssignmentMap,
    tick_loop: bool,
) -> SpillRegisterCache {
    let mut access_counts = HashMap::<i32, usize>::default();
    let mut incompatible_ranges = Vec::<(i32, u32)>::new();
    let mut indexed_stack_access = false;

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                MInst::Load {
                    base: BaseReg::StackFrame,
                    offset,
                    size: OpSize::S64,
                    ..
                }
                | MInst::Store {
                    base: BaseReg::StackFrame,
                    offset,
                    size: OpSize::S64,
                    ..
                } => {
                    *access_counts.entry(*offset).or_default() += 1;
                }
                MInst::Load {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::Store {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::AndStoreImm {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::OrStoreImm {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::OrStore {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::StoreImm {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                } => incompatible_ranges.push((*offset, size.bytes())),
                MInst::BranchPred {
                    predicate:
                        BranchPredicate::MemoryNonZero {
                            base: BaseReg::StackFrame,
                            offset,
                            size,
                        },
                    ..
                }
                | MInst::BranchlessFlagPublish {
                    predicate:
                        Some(BranchPredicate::MemoryNonZero {
                            base: BaseReg::StackFrame,
                            offset,
                            size,
                        }),
                    ..
                } => incompatible_ranges.push((*offset, size.bytes())),
                MInst::BranchPred {
                    predicate:
                        BranchPredicate::MemoryRangeNonZero {
                            base: BaseReg::StackFrame,
                            offset,
                            byte_len,
                        },
                    ..
                } => incompatible_ranges.push((*offset, u32::from(*byte_len))),
                MInst::LoadIndexed {
                    base: BaseReg::StackFrame,
                    ..
                }
                | MInst::StoreIndexed {
                    base: BaseReg::StackFrame,
                    ..
                }
                | MInst::OrStoreIndexed {
                    base: BaseReg::StackFrame,
                    ..
                } => indexed_stack_access = true,
                _ => {}
            }
        }
    }

    // An indexed frame access cannot be proven disjoint from any candidate.
    // Emission verification normally rejects it, but keep selection safe when
    // called independently by unit tests as well.
    if indexed_stack_access {
        return SpillRegisterCache::default();
    }

    let mut edge_slots = HashSet::<i32>::default();
    for edge in plan.edges() {
        for row in &edge.rows {
            if let ParallelCopyDestination::Stack(offset) = row.destination {
                edge_slots.insert(offset);
            }
            if let ParallelCopySource::Stack(offset) = row.source {
                edge_slots.insert(offset);
            }
        }
    }

    let mut candidates = access_counts
        .into_iter()
        .filter(|(offset, count)| {
            *count >= 4
                && !edge_slots.contains(offset)
                && !incompatible_ranges
                    .iter()
                    .any(|&(other_offset, other_size)| {
                        ranges_overlap(*offset, OpSize::S64.bytes(), other_offset, other_size)
                    })
        })
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|(offset, count)| (std::cmp::Reverse(*count), *offset));

    let assigned_vectors = assignment
        .sorted_x86_vectors()
        .into_iter()
        .filter_map(|(_, location)| match location {
            X86VectorLocation::Register(register) => Some(register),
            X86VectorLocation::Stack(_) => None,
        })
        .collect::<HashSet<_>>();
    let vector_scratch_used = assignment
        .sorted_x86_vectors()
        .into_iter()
        .any(|(_, location)| matches!(location, X86VectorLocation::Stack(_)));
    let register_limit = if tick_loop { 15u8 } else { 9u8 };
    let available_registers = (0..register_limit)
        .map(X86PhysVec)
        .filter(|register| !assigned_vectors.contains(register))
        .filter(|register| !(vector_scratch_used && register.0 == 5))
        .filter(|register| {
            !func
                .blocks
                .iter()
                .flat_map(|block| &block.insts)
                .any(|inst| super::x86_slp::clobbers_xmm(inst, *register))
        })
        .collect::<Vec<_>>();

    let mut cache = SpillRegisterCache::default();
    for (entry, ((offset, _), register)) in cache
        .entries
        .iter_mut()
        .zip(candidates.into_iter().zip(available_registers))
    {
        *entry = Some((offset, register));
    }
    cache
}

/// Per-function emission state, owned alongside the instruction assembler.
struct EmitAssembler {
    predicates: predicates::Predicates,
    facts: facts::MachineFacts,
    assembler: iced_x86::code_asm::CodeAssembler,
    sparse_writes: Vec<memory::SparseWrite>,
    context: EmissionContext,
}

#[derive(Clone, Copy)]
struct EmissionContext {
    spill_base: i32,
    scratch_base: i32,
    state_base: StateBaseStrategy,
    call_area: Option<i32>,
    caller_segment: extern_call::CallerSegment,
    pinned_xmms: u16,
    align_region_calls: bool,
    /// A function unit's frame window and the register holding its frame's
    /// address. Its arena (spills, scratch, call area) is then on the
    /// machine stack at RSP, one per activation, instead of in the state.
    frame: Option<(crate::native::function_unit::FrameWindow, AsmRegister64)>,
    /// The call stack of the function's calls of function units.
    call_stack: Option<celox_state_layout::CallStackLayout>,
}

impl EmitAssembler {
    fn set_label(&mut self, label: &mut CodeLabel) -> Result<(), IcedError> {
        self.assembler.set_label(label)?;
        self.facts = facts::MachineFacts::at(self.instructions().len());
        Ok(())
    }

    fn new(bitness: u32) -> Result<Self, IcedError> {
        Ok(Self {
            predicates: predicates::Predicates::default(),
            facts: facts::MachineFacts::default(),
            assembler: iced_x86::code_asm::CodeAssembler::new(bitness)?,
            sparse_writes: Vec::new(),
            context: EmissionContext {
                spill_base: 0,
                scratch_base: 0,
                state_base: StateBaseStrategy::Rbp,
                call_area: None,
                caller_segment: extern_call::CallerSegment::None,
                pinned_xmms: 0,
                align_region_calls: false,
                frame: None,
                call_stack: None,
            },
        })
    }
}

impl std::ops::Deref for EmitAssembler {
    type Target = iced_x86::code_asm::CodeAssembler;
    fn deref(&self) -> &Self::Target {
        &self.assembler
    }
}

impl std::ops::DerefMut for EmitAssembler {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.assembler
    }
}

// ────────────────────────────────────────────────────────────────
// Callee-saved register tracking
// ────────────────────────────────────────────────────────────────

const CALLEE_SAVED: &[PhysReg] = &[
    PhysReg::RBX,
    PhysReg::R12,
    PhysReg::R13,
    PhysReg::R14,
    PhysReg::R15,
    PhysReg::RBP,
];

fn used_callee_saved(
    func: &MFunction,
    assignment: &AssignmentMap,
    reserve_rbp_state_base: bool,
) -> Vec<PhysReg> {
    let mut used = PhysRegSet::new();
    for &preg in assignment.map.values() {
        used.insert(preg);
    }
    // Inline pseudos may use fixed scratch registers without defining a
    // VReg.  Their explicit clobber sets participate in allocation, and must
    // also participate in the System V callee-save contract.
    for inst in func.blocks.iter().flat_map(|block| &block.insts) {
        for &preg in clobbers(inst) {
            used.insert(preg);
        }
    }
    if reserve_rbp_state_base {
        used.insert(PhysReg::RBP);
    }
    // A function unit sets the frame register for itself; its caller keeps
    // its own frame there.
    if let Some(register) = crate::native::regalloc::assignment::frame_register(func) {
        used.insert(register);
    }
    CALLEE_SAVED
        .iter()
        .copied()
        .filter(|r| used.contains(r))
        .collect()
}

// ────────────────────────────────────────────────────────────────
// Emit result
// ────────────────────────────────────────────────────────────────

/// Result of code emission: raw machine code bytes.
pub struct EmitResult {
    pub code: Vec<u8>,
    /// Length of executable text before any RIP-relative constant tables.
    pub text_size: usize,
    /// Length of the hot prefix before a cold split barrier (equals `text_size`
    /// when no hot/cold split was requested).
    pub hot_text_size: usize,
    /// Stack frame size (bytes) for spill slots, excluding callee-saved pushes.
    pub frame_size: u32,
    /// Total bytes required by simulation state plus the per-function native
    /// spill/scratch/save arena.
    pub required_state_size: u32,
    /// Machine-code offsets for MIR basic-block entry labels.
    pub block_offsets: Vec<(BlockId, u64)>,
    /// Host feature bits actually required by instructions in this function.
    pub required_image_features: u8,
    /// 16-byte-aligned offset of the internal region entry point when a host
    /// C-ABI trampoline precedes a region-entry body (or `Some(0)` when the
    /// entry at offset 0 is already valid for both host and region calls).
    pub region_entry_offset: Option<usize>,
}

/// Prepend a 16-byte-aligned C-ABI host entry trampoline in front of a
/// `region_entry` function body. Host callers enter offset `0` (saving callee-
/// saved GPRs into `xmm9..14`, installing the state base, aligning `RSP`, and
/// calling the region entry), while compiled schedulers call
/// `region_entry_offset` directly via `NATIVE_REGION_CALL_TAG` without
/// touching `GS`/`FS` or saving XMMs.
pub(super) fn prepend_host_entry_trampoline(
    mut body: EmitResult,
    state_base: StateBaseStrategy,
) -> Result<EmitResult, EmitError> {
    let assemble = |pad: usize| -> Result<(Vec<u8>, u64), IcedError> {
        let mut asm = CodeAssembler::new(64)?;
        let mut region_label = asm.create_label();
        match state_base {
            StateBaseStrategy::Fs => {
                asm.rdfsbase(rax)?;
                asm.movq(xmm15, rax)?;
            }
            StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => {
                asm.rdgsbase(rax)?;
                asm.movq(xmm15, rax)?;
            }
            StateBaseStrategy::Rbp => {}
        }
        for (index, &reg) in CALLEE_SAVED.iter().enumerate() {
            asm.movq(saved_gpr_xmm(index), preg_to_reg64(reg))?;
        }
        match state_base {
            StateBaseStrategy::Fs => asm.wrfsbase(rdi)?,
            StateBaseStrategy::Gs => asm.wrgsbase(rdi)?,
            StateBaseStrategy::Rbp => asm.mov(rbp, rdi)?,
            StateBaseStrategy::RbpGs => {
                asm.wrgsbase(rdi)?;
                asm.mov(rbp, rdi)?;
            }
        }
        // Host enters with RSP = 8 (mod 16); subtracting 8 aligns RSP to 0
        // (mod 16) before `call`, so the region body sees RSP = 8 (mod 16),
        // matching `emit_region_call`.
        asm.sub(rsp, 8)?;
        asm.call(region_label)?;
        asm.add(rsp, 8)?;
        for (index, &reg) in CALLEE_SAVED.iter().enumerate().rev() {
            asm.movq(preg_to_reg64(reg), saved_gpr_xmm(index))?;
        }
        match state_base {
            StateBaseStrategy::Fs => {
                asm.movq(r11, xmm15)?;
                asm.wrfsbase(r11)?;
            }
            StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => {
                asm.movq(r11, xmm15)?;
                asm.wrgsbase(r11)?;
            }
            StateBaseStrategy::Rbp => {}
        }
        asm.ret()?;
        if pad > 0 {
            asm.db(&vec![0xCCu8; pad])?;
        }
        asm.set_label(&mut region_label)?;
        asm.zero_bytes()?;
        let assembled =
            asm.assemble_options(0, BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS)?;
        let ip = assembled.label_ip(&region_label)?;
        Ok((assembled.inner.code_buffer, ip))
    };

    let (raw, raw_ip) = assemble(0)?;
    let raw_len = raw.len();
    debug_assert_eq!(raw_ip as usize, raw_len);
    let region_start = raw_len.next_multiple_of(16);
    let (mut prefix, region_ip) = if region_start == raw_len {
        (raw, raw_ip)
    } else {
        assemble(region_start - raw_len)?
    };
    debug_assert_eq!(prefix.len(), region_start);
    debug_assert_eq!(region_ip as usize, region_start);

    prefix.reserve(body.code.len());
    prefix.extend_from_slice(&body.code);
    for (_, offset) in &mut body.block_offsets {
        *offset += region_start as u64;
    }
    body.code = prefix;
    body.text_size += region_start;
    body.hot_text_size += region_start;
    body.region_entry_offset = Some(region_start);
    Ok(body)
}

/// Exact intermediate forms captured while emitting one native function.
///
/// This is populated only for an explicit compilation trace.  Keeping the
/// snapshots inside `emit_chained_eu_groups` guarantees that the dump observes
/// the same merged SIR, MIR, allocation, and machine code as the executable
/// function instead of independently lowering the source execution units.
#[derive(Default)]
pub struct NativeFunctionTrace {
    pub optimized_sir: String,
    pub reactive_graph: String,
    pub state_layout: String,
    pub mir_before_regalloc: String,
    pub mir_after_late_memory_folds: String,
    pub mir_after_scheduling: String,
    pub mir_after_regalloc: String,
    pub register_assignment: String,
    pub spill_frame_size: u32,
    pub disassembly: String,
}

/// Failure of the final MIR/assignment contract required by x86 encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitInputError {
    pub rule: &'static str,
    pub block: Option<BlockId>,
    pub instruction: Option<usize>,
    pub value: Option<VReg>,
    pub message: String,
}

impl EmitInputError {
    fn new(
        rule: &'static str,
        block: Option<BlockId>,
        instruction: Option<usize>,
        value: Option<VReg>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            block,
            instruction,
            value,
            message: message.into(),
        }
    }
}

impl fmt::Display for EmitInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "native emission input [{}]", self.rule)?;
        if let Some(block) = self.block {
            write!(formatter, " at {block}")?;
        }
        if let Some(instruction) = self.instruction {
            write!(formatter, "/i{instruction}")?;
        }
        if let Some(value) = self.value {
            write!(formatter, " value={value}")?;
        }
        write!(formatter, ": {}", self.message)
    }
}

impl std::error::Error for EmitInputError {}

/// Structured failure while validating SSA destruction or encoding x86-64.
#[derive(Debug)]
pub enum EmitError {
    Mir(crate::native::mir_verify::MirVerifyError),
    Input(EmitInputError),
    SsaDestruction(SsaDestructionError),
    Assembly(IcedError),
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mir(error) => error.fmt(f),
            Self::Input(error) => error.fmt(f),
            Self::SsaDestruction(error) => error.fmt(f),
            Self::Assembly(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EmitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Mir(error) => Some(error),
            Self::Input(error) => Some(error),
            Self::SsaDestruction(error) => Some(error),
            Self::Assembly(error) => Some(error),
        }
    }
}

impl From<SsaDestructionError> for EmitError {
    fn from(error: SsaDestructionError) -> Self {
        Self::SsaDestruction(error)
    }
}

impl From<EmitInputError> for EmitError {
    fn from(error: EmitInputError) -> Self {
        Self::Input(error)
    }
}

impl From<IcedError> for EmitError {
    fn from(error: IcedError) -> Self {
        Self::Assembly(error)
    }
}

/// Failure while compiling a merged MIR function through allocation and x86
/// encoding.  Allocation diagnostics retain their phase/rule/location rather
/// than being collapsed into a panic.
#[derive(Debug)]
pub enum ChainedEmitError {
    Sir {
        phase: &'static str,
        error: crate::verify::SirVerifyError,
    },
    Mir {
        phase: &'static str,
        error: crate::native::mir_verify::MirVerifyError,
    },
    Analysis {
        phase: &'static str,
        message: String,
    },
    Regalloc(crate::native::regalloc::RegallocError),
    Input(EmitInputError),
    SsaDestruction(SsaDestructionError),
    Assembly(IcedError),
    /// The compile observed its cancellation token; not a backend defect.
    Cancelled,
}

impl fmt::Display for ChainedEmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sir { phase, error } => write!(f, "{phase}: {error}"),
            Self::Mir { phase, error } => write!(f, "{phase}: {error}"),
            Self::Analysis { phase, message } => write!(f, "{phase}: {message}"),
            Self::Regalloc(error) => error.fmt(f),
            Self::Input(error) => error.fmt(f),
            Self::SsaDestruction(error) => error.fmt(f),
            Self::Assembly(error) => error.fmt(f),
            Self::Cancelled => f.write_str("compilation was cancelled"),
        }
    }
}

impl std::error::Error for ChainedEmitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sir { error, .. } => Some(error),
            Self::Mir { error, .. } => Some(error),
            Self::Analysis { .. } => None,
            Self::Regalloc(error) => Some(error),
            Self::Input(error) => Some(error),
            Self::SsaDestruction(error) => Some(error),
            Self::Assembly(error) => Some(error),
            Self::Cancelled => None,
        }
    }
}

impl From<crate::native::regalloc::RegallocError> for ChainedEmitError {
    fn from(error: crate::native::regalloc::RegallocError) -> Self {
        Self::Regalloc(error)
    }
}

impl From<SsaDestructionError> for ChainedEmitError {
    fn from(error: SsaDestructionError) -> Self {
        Self::SsaDestruction(error)
    }
}

impl From<IcedError> for ChainedEmitError {
    fn from(error: IcedError) -> Self {
        Self::Assembly(error)
    }
}

impl From<EmitError> for ChainedEmitError {
    fn from(error: EmitError) -> Self {
        match error {
            EmitError::Mir(error) => Self::Mir {
                phase: "before x86 emission",
                error,
            },
            EmitError::Input(error) => Self::Input(error),
            EmitError::SsaDestruction(error) => Self::SsaDestruction(error),
            EmitError::Assembly(error) => Self::Assembly(error),
        }
    }
}

/// Disassemble the emitted code to a string (NASM syntax).
pub fn disassemble(code: &[u8], base_addr: u64) -> String {
    disassemble_with_block_offsets(code, base_addr, &[])
}

fn disassemble_with_block_offsets(
    code: &[u8],
    base_addr: u64,
    block_offsets: &[(BlockId, u64)],
) -> String {
    use iced_x86::{Decoder, DecoderOptions, Formatter, NasmFormatter};
    let mut decoder = Decoder::with_ip(64, code, base_addr, DecoderOptions::NONE);
    let mut formatter = NasmFormatter::new();
    let mut output = String::new();
    let mut instruction = iced_x86::Instruction::default();
    let mut labels = block_offsets.to_vec();
    labels.sort_unstable_by_key(|(block, offset)| (*offset, *block));
    let mut next_label = 0usize;
    while decoder.can_decode() {
        decoder.decode_out(&mut instruction);
        let offset = instruction.ip().saturating_sub(base_addr);
        while labels
            .get(next_label)
            .is_some_and(|(_, label_offset)| *label_offset == offset)
        {
            output.push_str(&format!("bb{}:\n", labels[next_label].0.0));
            next_label += 1;
        }
        let mut text = String::new();
        formatter.format(&instruction, &mut text);
        output.push_str(&format!("  {:#010x}  {}\n", instruction.ip(), text));
    }
    output
}

// ────────────────────────────────────────────────────────────────
// Main emit function
// ────────────────────────────────────────────────────────────────

/// Emit x86-64 machine code for an MFunction with physical register assignment.
pub fn emit(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
) -> Result<EmitResult, EmitError> {
    verify_emission_inputs(func, assignment, spill_frame_size, false)?;
    let plan = SsaDestructionPlan::build(func, assignment)?;
    plan.verify(func, assignment, spill_frame_size)?;
    emit_planned(
        func,
        assignment,
        spill_frame_size,
        inferred_standalone_state_size(func),
        &plan,
        false,
        false,
    )
}

/// Emit a caller with disjoint storage above every generated callee's arena.
/// Pass `required_state_size` from each reachable callee's `EmitResult`;
/// each callee must itself have been emitted with its own callees' extents.
/// `state_size` describes the common semantic state, not an arena reservation.
pub fn emit_with_callees(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    callee_ends: &[usize],
) -> Result<EmitResult, EmitError> {
    verify_emission_inputs(func, assignment, spill_frame_size, false)?;
    let plan = SsaDestructionPlan::build(func, assignment)?;
    plan.verify(func, assignment, spill_frame_size)?;
    emit_planned_with_callees(
        func,
        assignment,
        spill_frame_size,
        state_size,
        &plan,
        false,
        false,
        callee_ends,
    )
}

/// Direct emitter tests do not carry a complete `MemoryLayout`. Place their
/// native arena beyond every statically named SimState byte plus a guard so
/// test-owned sentinel bytes cannot alias prologue/scratch storage.
fn inferred_standalone_state_size(func: &MFunction) -> usize {
    let static_end = func
        .blocks
        .iter()
        .flat_map(|block| &block.insts)
        .flat_map(|inst| {
            [
                super::memory_effect::reads(inst),
                super::memory_effect::writes(inst),
            ]
        })
        .flat_map(|effects| effects.ranges().collect::<Vec<_>>())
        .filter(|range| range.base == BaseReg::SimState && range.offset >= 0)
        .filter_map(|range| usize::try_from(range.end()?).ok())
        .max()
        .unwrap_or(0);
    static_end.saturating_add(4096)
}

/// Emit using the allocation phase's explicit SSA destruction artifact.
/// Verification is intentionally repeated immediately before encoding so a
/// stale or accidentally modified plan cannot reach the emitter.
pub(crate) fn emit_with_plan(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    callee_ends: &[usize],
    plan: &SsaDestructionPlan,
) -> Result<EmitResult, EmitError> {
    verify_emission_inputs(func, assignment, spill_frame_size, false)?;
    plan.verify(func, assignment, spill_frame_size)?;
    emit_planned_with_callees(
        func,
        assignment,
        spill_frame_size,
        state_size,
        plan,
        false,
        false,
        callee_ends,
    )
}

fn emit_with_plan_tick_loop(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    callee_ends: &[usize],
    plan: &SsaDestructionPlan,
    check_runtime_events: bool,
) -> Result<EmitResult, EmitError> {
    verify_emission_inputs(func, assignment, spill_frame_size, true)?;
    plan.verify(func, assignment, spill_frame_size)?;
    emit_planned_with_callees(
        func,
        assignment,
        spill_frame_size,
        state_size,
        plan,
        true,
        check_runtime_events,
        callee_ends,
    )
}

fn verify_emission_inputs(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    tick_loop: bool,
) -> Result<(), EmitError> {
    func.verify_result().map_err(EmitError::Mir)?;

    let vector_entries = assignment.sorted_x86_vectors();
    let has_vector_spill = vector_entries
        .iter()
        .any(|(_, location)| matches!(location, X86VectorLocation::Stack(_)));
    let register_limit = if tick_loop { 15 } else { 9 };
    for (value, location) in vector_entries {
        match location {
            X86VectorLocation::Register(register)
                if register.0 < register_limit && !(has_vector_spill && register.0 == 5) => {}
            X86VectorLocation::Stack(offset)
                if offset >= 0
                    && offset % 16 == 0
                    && u32::try_from(offset)
                        .ok()
                        .and_then(|offset| offset.checked_add(16))
                        .is_some_and(|end| end <= spill_frame_size) => {}
            _ => {
                return Err(EmitInputError::new(
                    "EMIT.X86_VECTOR_LOCATION",
                    None,
                    None,
                    None,
                    format!(
                        "{value} has invalid location {location:?} in {spill_frame_size}-byte spill frame"
                    ),
                )
                .into());
            }
        }
    }

    for block in &func.blocks {
        for (instruction, inst) in block.insts.iter().enumerate() {
            if let Some(value) = inst.def()
                && assignment.get(value).is_none()
            {
                return Err(EmitInputError::new(
                    "EMIT.ASSIGNMENT_COMPLETE",
                    Some(block.id),
                    Some(instruction),
                    Some(value),
                    "instruction definition has no physical register assignment",
                )
                .into());
            }
            for value in inst.uses() {
                if assignment.get(value).is_none() {
                    return Err(EmitInputError::new(
                        "EMIT.ASSIGNMENT_COMPLETE",
                        Some(block.id),
                        Some(instruction),
                        Some(value),
                        "instruction operand has no physical register assignment",
                    )
                    .into());
                }
            }
            match inst {
                MInst::Load {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                }
                | MInst::Store {
                    base: BaseReg::StackFrame,
                    offset,
                    size,
                    ..
                } => verify_stack_frame_access(
                    block.id,
                    instruction,
                    *offset,
                    *size,
                    spill_frame_size,
                )?,
                MInst::LoadIndexed {
                    base: BaseReg::StackFrame,
                    ..
                }
                | MInst::StoreIndexed {
                    base: BaseReg::StackFrame,
                    ..
                }
                | MInst::OrStoreIndexed {
                    base: BaseReg::StackFrame,
                    ..
                } => {
                    return Err(EmitInputError::new(
                        "EMIT.STACK_FRAME_INDEXED",
                        Some(block.id),
                        Some(instruction),
                        None,
                        "indexed stack-frame access has no statically provable frame bound",
                    )
                    .into());
                }
                _ => {}
            }
        }
    }

    if spill_frame_size > (i32::MAX as u32).saturating_sub(15) {
        return Err(EmitInputError::new(
            "EMIT.FRAME_SIZE_RANGE",
            None,
            None,
            None,
            "aligned spill frame exceeds signed 32-bit x86 displacement",
        )
        .into());
    }
    Ok(())
}

/// Check what emission relies on in a function unit: it runs no tick loop,
/// only the call of a function unit (whose callee restores it) changes the
/// frame register, and only accesses whose operand the emitter redirects to
/// the frame register reach the frame window.
fn verify_function_unit(func: &MFunction, tick_loop: bool) -> Result<(), EmitError> {
    let error = |block, instruction, message: &str| {
        EmitError::from(EmitInputError::new(
            "EMIT.FUNCTION_UNIT",
            block,
            instruction,
            None,
            message,
        ))
    };
    if tick_loop {
        return Err(error(None, None, "a function unit runs no tick loop"));
    }
    let (Some(window), Some(register)) = (
        func.frame_window,
        crate::native::regalloc::assignment::frame_register(func),
    ) else {
        return Ok(());
    };
    for block in &func.blocks {
        for (index, inst) in block.insts.iter().enumerate() {
            let function_call = matches!(inst, MInst::CallExtern { func, .. }
                if celox_sir::extern_abi::native_function_slot(*func).is_some());
            if !function_call && clobbers(inst).contains(&register) {
                return Err(error(
                    Some(block.id),
                    Some(index),
                    "an instruction of a function unit changes its frame register",
                ));
            }
            let redirected = matches!(
                inst,
                MInst::Load { .. }
                    | MInst::Store { .. }
                    | MInst::AndStoreImm { .. }
                    | MInst::OrStoreImm { .. }
                    | MInst::OrStore { .. }
                    | MInst::StoreImm { .. }
                    | MInst::LoadIndexed { .. }
                    | MInst::StoreIndexed { .. }
                    | MInst::OrStoreIndexed { .. }
                    | MInst::BranchPred {
                        predicate: BranchPredicate::MemoryNonZero { .. }
                            | BranchPredicate::MemoryRangeNonZero { .. },
                        ..
                    }
                    | MInst::BranchlessFlagPublish { .. }
                    | MInst::X86Simd(X86SimdInst::Load128 { .. } | X86SimdInst::Store128 { .. })
                    | MInst::PackedLaneCompare { .. }
                    | MInst::MemCopy { .. }
                    | MInst::MemFill { .. }
            );
            let (start, end) = (
                i64::from(window.base),
                i64::from(window.base) + i64::from(window.size),
            );
            let ranges: Vec<_> = [
                super::memory_effect::reads(inst),
                super::memory_effect::writes(inst),
            ]
            .iter()
            .flat_map(|effects| effects.ranges().collect::<Vec<_>>())
            .filter(|range| {
                range.base == BaseReg::SimState
                    && range.offset < end
                    && range.end().is_none_or(|range_end| range_end > start)
            })
            .collect();
            if !ranges.is_empty() && !redirected {
                return Err(error(
                    Some(block.id),
                    Some(index),
                    "a frame slot access has no operand the frame register can address",
                ));
            }
            // The frame register addresses a range from where it starts: one
            // that also reaches state outside the window has no operand.
            if ranges.iter().any(|range| {
                range.offset < start || range.end().is_none_or(|range_end| range_end > end)
            }) {
                return Err(error(
                    Some(block.id),
                    Some(index),
                    "a memory access reaches both a function unit's frame and other state",
                ));
            }
        }
    }
    Ok(())
}

fn verify_stack_frame_access(
    block: BlockId,
    instruction: usize,
    offset: i32,
    size: OpSize,
    spill_frame_size: u32,
) -> Result<(), EmitError> {
    let bytes = size.bytes();
    let valid = offset >= 0
        && u32::try_from(offset)
            .ok()
            .filter(|offset| offset % bytes == 0)
            .and_then(|offset| offset.checked_add(bytes))
            .is_some_and(|end| end <= spill_frame_size);
    if valid {
        return Ok(());
    }
    Err(EmitInputError::new(
        "EMIT.STACK_FRAME_ACCESS",
        Some(block),
        Some(instruction),
        None,
        format!(
            "{}-byte stack access at offset {offset} is not naturally aligned inside {spill_frame_size} bytes",
            bytes
        ),
    )
    .into())
}

fn emit_planned(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    plan: &SsaDestructionPlan,
    tick_loop: bool,
    check_runtime_events: bool,
) -> Result<EmitResult, EmitError> {
    emit_planned_with_callees(
        func,
        assignment,
        spill_frame_size,
        state_size,
        plan,
        tick_loop,
        check_runtime_events,
        &[],
    )
}

/// Counter width used by PGO basic-block instrumentation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PgoCounterWidth {
    /// 32-bit `inc dword ptr [state + off]` for short online JIT-PGO sampling windows.
    #[default]
    U32,
    /// 64-bit `inc qword ptr [state + off]` for full-run offline AOT PGO training.
    U64,
}

/// Optional overrides supplied by online or offline PGO when emitting
/// instrumented profiling builds or profile-guided hot/cold code layouts.
#[derive(Default)]
pub(crate) struct EmitOverrides<'a> {
    /// Explicit physical block layout order (permutation of `0..func.blocks.len()`
    /// with `order[0] == 0`). When `None`, `emission_block_order` is used.
    pub(crate) block_order: Option<Vec<usize>>,
    /// First index in `block_order` belonging to the warm/cold tail. When set,
    /// the epilogue is emitted immediately after the hot prefix followed by a
    /// 64-byte `0xCC` barrier so hot and cold blocks never share an L1i line.
    pub(crate) cold_split_order_idx: Option<usize>,
    /// Per-block (`bi -> Option<i32>`) `SimState`-relative byte offset of a
    /// counter to increment (`inc dword/qword ptr [state + off]`) at block entry.
    pub(crate) block_counters: Option<&'a [Option<i32>]>,
    /// Counter element width for `block_counters` (`U32` online, `U64` offline).
    pub(crate) counter_width: PgoCounterWidth,
    /// Skip `shorten_absolute_moves` (useful for throwaway instrumented builds).
    pub(crate) skip_shorten: bool,
    /// Skip `RETURN_NEW_INSTRUCTION_OFFSETS` and per-block offset extraction
    /// when perf-map / disassembly labels are not needed.
    pub(crate) skip_block_offsets: bool,
}

/// Callee extents include their own recursively reserved callees. The state
/// pointer stays unchanged; only the caller's private arena is placed above
/// those complete extents. Merely using the same semantic state size for both
/// functions is not sufficient to isolate live spills and pinned saves.
fn emit_planned_with_callees(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    plan: &SsaDestructionPlan,
    tick_loop: bool,
    check_runtime_events: bool,
    callee_ends: &[usize],
) -> Result<EmitResult, EmitError> {
    emit_planned_with_callees_overrides(
        func,
        assignment,
        spill_frame_size,
        state_size,
        plan,
        tick_loop,
        check_runtime_events,
        callee_ends,
        EmitOverrides::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_planned_with_callees_overrides(
    func: &MFunction,
    assignment: &AssignmentMap,
    spill_frame_size: u32,
    state_size: usize,
    plan: &SsaDestructionPlan,
    tick_loop: bool,
    check_runtime_events: bool,
    callee_ends: &[usize],
    overrides: EmitOverrides<'_>,
) -> Result<EmitResult, EmitError> {
    let has_kernels = func.blocks.iter().flat_map(|b| &b.insts).any(|inst|
        matches!(inst, MInst::CallExtern { func, .. } if celox_sir::extern_abi::native_kernel_index(*func).is_some()));
    if has_kernels && (callee_ends.is_empty() || callee_ends.contains(&0)) {
        return Err(EmitInputError::new(
            "EMIT.NATIVE_CALLEE_ARENA",
            None,
            None,
            None,
            "generated kernel calls require the callees' complete required_state_size extents",
        )
        .into());
    }
    let state_size = callee_ends.iter().copied().fold(state_size, usize::max);
    let mut uses_bmi2 = false;
    let mut uses_avx = false;
    let mut uses_popcnt = false;
    for inst in func.blocks.iter().flat_map(|block| &block.insts) {
        uses_bmi2 |= matches!(inst, MInst::Pext { .. } | MInst::Pdep { .. })
            || matches!(
                inst,
                MInst::Shr { .. } | MInst::Shl { .. } | MInst::Sar { .. }
            ) && matches!(
                func.target_features.variable_shift_encoding(),
                VariableShiftEncoding::Bmi2
            );
        uses_avx |= func.target_features.avx()
            && matches!(
                inst,
                MInst::X86Simd(
                    X86SimdInst::Zero128 { .. }
                        | X86SimdInst::Load128 { .. }
                        | X86SimdInst::Binary128 { .. }
                        | X86SimdInst::Store128 { .. }
                ) | MInst::BranchPred {
                    predicate: BranchPredicate::MemoryRangeNonZero { .. },
                    ..
                }
            );
        uses_popcnt |= matches!(inst, MInst::Popcnt { .. });
    }
    let mut required_image_features = super::features::emitted_image_feature_bits(
        func.target_features,
        uses_bmi2,
        uses_avx,
        uses_popcnt,
    );
    let mut asm = EmitAssembler::new(64)?;
    let block_order = overrides
        .block_order
        .unwrap_or_else(|| emission_block_order(func));
    let cold_split_order_idx = overrides
        .cold_split_order_idx
        .filter(|&idx| idx > 0 && idx < block_order.len());
    let block_counters = overrides.block_counters;

    // Empty layout fallthrough chains share the label of the next block that
    // emits code. iced permits only one label on an instruction, so distinct
    // BlockIds at the same machine-code IP must be aliases here rather than
    // zero-length pseudo instructions in the assembler stream.
    let mut block_labels = BlockLabels::new(
        &mut asm,
        func,
        assignment,
        plan,
        &block_order,
        cold_split_order_idx,
        block_counters,
    );
    let mut constant_table_labels = func
        .constant_tables()
        .iter()
        .map(|_| asm.create_label())
        .collect::<Vec<_>>();
    let mut jump_table_labels = HashMap::<(BlockId, usize), CodeLabel>::default();
    for block in &func.blocks {
        for (instruction, inst) in block.insts.iter().enumerate() {
            if matches!(inst, MInst::JumpTable { .. }) {
                jump_table_labels.insert((block.id, instruction), asm.create_label());
            }
        }
    }

    let state_base = func.target_features.state_base();
    let frame_register = crate::native::regalloc::assignment::frame_register(func);
    if frame_register.is_some() {
        verify_function_unit(func, tick_loop)?;
    }
    // A function unit may be running more than once at a time, so its arena
    // is on the machine stack, from offset 0 at RSP, one per activation.
    let arena = NativeArenaLayout::build(
        func,
        assignment,
        if frame_register.is_some() {
            0
        } else {
            state_size
        },
        spill_frame_size,
        state_base,
        tick_loop,
    )?;
    // A function unit is entered with RSP = 8 (mod 16), just below its return
    // address. Reserving the arena rounded up to 16 bytes plus 8 more leaves
    // RSP a multiple of 16, so the 16-aligned offsets the arena gives vector
    // spills are 16-aligned addresses, which legacy SSE memory operands
    // require; extern calls size their frames for that RSP.
    let stack_arena = if frame_register.is_some() {
        arena
            .total_size
            .next_multiple_of(16)
            .checked_add(8)
            .and_then(|size| i32::try_from(size).ok())
            .ok_or_else(|| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "a function unit's arena exceeds i32",
                )
            })?
    } else {
        0
    };
    debug_assert!(arena.scratch_size >= 4 * 8);
    asm.context.spill_base = arena.spill_base;
    asm.context.scratch_base = arena.scratch_base;
    // XMM15 holds the tick count or the caller's segment base, and
    // XMM9-XMM14 the callee-saved GPRs stashed outside a tick loop.
    let mut pinned_xmms = 0u16;
    if tick_loop || state_base.uses_segment_base() {
        pinned_xmms |= 1 << 15;
    }
    if arena.loop_gpr_save_base.is_none() {
        for index in 0..arena.callee_saved.len() {
            pinned_xmms |= 1 << (9 + index);
        }
    }
    extern_call::set_call_area(
        &mut asm,
        arena.call_area,
        match (tick_loop, state_base) {
            (_, StateBaseStrategy::Rbp) => extern_call::CallerSegment::None,
            (false, _) => extern_call::CallerSegment::Xmm15,
            (true, _) => extern_call::CallerSegment::Arena(
                arena.loop_segment_save.expect("loop segment save"),
            ),
        },
        // A region inherits these registers from the surrounding host entry.
        // Its own arithmetic uses XMM0..8. Only an actual ABI call can destroy them.
        if func.region_entry {
            0xfe00
        } else {
            pinned_xmms
        },
    );
    asm.context.state_base = state_base;
    asm.context.frame = func
        .frame_window
        .zip(frame_register)
        .map(|(window, register)| (window, preg_to_reg64(register)));
    // Align a stackless caller once, independently of how many regions it visits.
    asm.context.align_region_calls = frame_register.is_none()
        && func
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .any(|inst| {
                matches!(inst, MInst::CallExtern { func, .. }
                if celox_sir::extern_abi::native_region_index(*func).is_some())
            });
    asm.context.call_stack = func.call_stack;
    let context = asm.context;
    // Every guard of a function call that fails traps here.
    let mut call_trap = asm.create_label();
    let mut call_trap_used = false;

    let mut epilogue_label = asm.create_label();
    let mut tick_loop_success_label = tick_loop.then(|| asm.create_label());
    let use_counts = count_vreg_uses(func, plan);
    asm.predicates.prepare(func, &use_counts);
    let spill_register_cache = select_spill_register_cache(func, plan, assignment, tick_loop);
    let tick_loop_entry = tick_loop
        .then(|| branch_label(&block_labels, func.blocks[0].id))
        .transpose()?;

    // ── Prologue ──
    if !func.region_entry {
        emit_prologue(
            &mut asm,
            &arena,
            context,
            state_base,
            stack_arena,
            tick_loop,
            check_runtime_events,
        )?;
    }

    if context.align_region_calls {
        asm.sub(rsp, 8)?;
    }

    // ── Blocks ──
    let epilogue_order_idx = cold_split_order_idx.unwrap_or(block_order.len());
    let mut cold_split_label = cold_split_order_idx.map(|_| asm.create_label());
    let mut epilogue_emitted = false;
    let mut previous_canonical_label = None;
    for (order_idx, &bi) in block_order.iter().enumerate() {
        if cold_split_order_idx == Some(order_idx) {
            // Emit the shared epilogue right at the end of the hot section so
            // hot returns stay inside the hot L1i working set, then place a
            // full 64-byte cache-line barrier before the cold tail.
            if func.region_entry {
                asm.set_label(&mut epilogue_label)?;
                if context.align_region_calls {
                    asm.add(rsp, 8)?;
                }
                asm.ret()?;
            } else {
                emit_epilogue(
                    &mut asm,
                    &arena,
                    context,
                    state_base,
                    stack_arena,
                    tick_loop,
                    &mut tick_loop_success_label,
                    &mut epilogue_label,
                )?;
            }
            epilogue_emitted = true;
            if let Some(ref mut label) = cold_split_label {
                asm.set_label(label)?;
            }
            asm.db(&[0xCC; 64])?;
            previous_canonical_label = None;
        }
        let block = &func.blocks[bi];
        let next_block_id = if cold_split_order_idx == Some(order_idx + 1) {
            None
        } else {
            block_order
                .get(order_idx + 1)
                .map(|&next_bi| func.blocks[next_bi].id)
        };

        let canonical_label = block_labels.index(block.id)?;
        if previous_canonical_label != Some(canonical_label) {
            block_labels.bind(&mut asm, block.id, canonical_label)?;
        }
        previous_canonical_label = Some(canonical_label);

        if let Some(counter_offset) = block_counters.and_then(|counters| counters[bi]) {
            let mem = mem_operand(&context, BaseReg::SimState, counter_offset);
            match overrides.counter_width {
                PgoCounterWidth::U32 => asm.inc(dword_ptr(mem))?,
                PgoCounterWidth::U64 => asm.inc(qword_ptr(mem))?,
            }
        }

        let fallthrough_continuation = block.insts[..block.insts.len() - 1]
            .iter()
            .rposition(|inst| !instruction_emits_no_code(inst, assignment))
            .zip(next_block_id.filter(|&next| {
                matches!(block.terminator(), Some(MInst::Jump { target }) if *target == next)
                    && !plan
                        .edge(block.id, next)
                        .is_some_and(|edge| edge.has_effective_copies())
            }))
            .map(|(instruction, next)| block_labels.index(next).map(|label| (instruction, label)))
            .transpose()?;

        let mut inst_idx = 0usize;
        while inst_idx < block.insts.len() {
            let inst = &block.insts[inst_idx];
            match inst {
                MInst::Return => {
                    if tick_loop {
                        asm.movq(rax, xmm15)?;
                        asm.dec(rax)?;
                        asm.movq(xmm15, rax)?;
                        asm.jz(tick_loop_success_label.expect("tick-loop success label"))?;
                        if check_runtime_events {
                            asm.mov(
                                rax,
                                qword_ptr(mem_operand(
                                    &context,
                                    BaseReg::SimState,
                                    STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET as i32,
                                )),
                            )?;
                            asm.mov(rax, qword_ptr(rax))?;
                            asm.cmp(
                                rax,
                                qword_ptr(mem_operand(
                                    &context,
                                    BaseReg::SimState,
                                    STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET as i32,
                                )),
                            )?;
                            asm.jne(tick_loop_success_label.expect("tick-loop success label"))?;
                        }
                        asm.jmp(tick_loop_entry.expect("tick-loop entry label"))?;
                    } else {
                        asm.xor(eax, eax)?;
                        if cold_split_order_idx.is_none() || order_idx + 1 != epilogue_order_idx {
                            asm.jmp(epilogue_label)?;
                        }
                    }
                }
                MInst::CallExtern { func, .. }
                    if celox_sir::extern_abi::native_function_guard(*func).is_some() =>
                {
                    let frame_size = celox_sir::extern_abi::native_function_guard(*func)
                        .expect("matched a function guard");
                    extern_call::emit_call_guard(&mut asm, frame_size, call_trap)?;
                    call_trap_used = true;
                }
                MInst::CallExtern { func, arg_count }
                    if celox_sir::extern_abi::native_kernel_index(*func).is_some()
                        || celox_sir::extern_abi::native_function_slot(*func).is_some() =>
                {
                    if let Some(slot) = celox_sir::extern_abi::native_region_index(*func) {
                        extern_call::emit_region_call(&mut asm, slot)?;
                    } else {
                        extern_call::emit_call_extern(&mut asm, *func, *arg_count)?;
                    }
                    if celox_sir::extern_abi::native_function_slot(*func).is_some() {
                        // The callee left the depth where its guard put it,
                        // whatever its status.
                        extern_call::emit_call_return(&mut asm)?;
                    }
                    // The call restored our state base and pinned registers.
                    // RAX still holds the complete signed callee status.
                    asm.test(rax, rax)?;
                    if tick_loop {
                        let mut success = asm.create_label();
                        asm.jz(success)?;
                        // Match ReturnError's completed-tick accounting while
                        // retaining RAX for the common epilogue.
                        asm.movq(r10, xmm15)?;
                        asm.dec(r10)?;
                        asm.movq(xmm15, r10)?;
                        asm.jmp(epilogue_label)?;
                        asm.set_label(&mut success)?;
                        // A following MIR block may start here; code_asm
                        // cannot bind two labels to the same instruction.
                        asm.nop()?;
                    } else {
                        asm.jnz(epilogue_label)?;
                    }
                }
                MInst::ReturnError { code } => {
                    if tick_loop {
                        asm.movq(rax, xmm15)?;
                        asm.dec(rax)?;
                        asm.movq(xmm15, rax)?;
                    }
                    if let Ok(code) = u32::try_from(*code) {
                        asm.mov(eax, code)?;
                    } else {
                        // Fatal captures use negative statuses; preserve the
                        // complete i64 return value instead of zero-extending.
                        asm.mov(rax, *code as u64)?;
                    }
                    asm.jmp(epilogue_label)?;
                }
                MInst::Jump { target } => {
                    let edge = plan
                        .edge(block.id, *target)
                        .filter(|edge| edge.has_effective_copies());
                    emit_parallel_copy_plan(&mut asm, edge)?;
                    if next_block_id != Some(*target) {
                        asm.jmp(branch_label(&block_labels, *target)?)?;
                    }
                }
                MInst::Branch {
                    cond,
                    true_bb,
                    false_bb,
                } => {
                    asm.test_zero(resolve(assignment, *cond))?;
                    emit_branch_with_edge_copies(
                        &mut asm,
                        &block_labels,
                        plan,
                        block.id,
                        *true_bb,
                        *false_bb,
                        next_block_id,
                        EmittedBranchCondition::NonZero,
                    )?;
                }
                MInst::BranchPred {
                    predicate,
                    true_bb,
                    false_bb,
                } => {
                    let condition = emit_branch_predicate(&mut asm, *predicate, assignment)?;
                    emit_branch_with_edge_copies(
                        &mut asm,
                        &block_labels,
                        plan,
                        block.id,
                        *true_bb,
                        *false_bb,
                        next_block_id,
                        condition,
                    )?;
                }
                MInst::JumpTable {
                    index,
                    table_base,
                    target,
                    ..
                } => {
                    let index = preg_to_reg64(resolve(assignment, *index));
                    let table_base = preg_to_reg64(resolve(assignment, *table_base));
                    let target = preg_to_reg64(resolve(assignment, *target));
                    let label = jump_table_labels[&(block.id, inst_idx)];
                    asm.lea(table_base, ptr(label))?;
                    asm.movsxd(target, dword_ptr(table_base + index * 4))?;
                    asm.add(target, table_base)?;
                    asm.jmp(target)?;
                }
                MInst::UDiv { dst, lhs, rhs } => {
                    emit_divrem(&mut asm, assignment, *dst, *lhs, *rhs, DivOp::Div)?;
                }
                MInst::URem { dst, lhs, rhs } => {
                    emit_divrem(&mut asm, assignment, *dst, *lhs, *rhs, DivOp::Rem)?;
                }
                MInst::SDiv { dst, lhs, rhs } => {
                    emit_divrem(&mut asm, assignment, *dst, *lhs, *rhs, DivOp::SDiv)?;
                }
                MInst::SRem { dst, lhs, rhs } => {
                    emit_divrem(&mut asm, assignment, *dst, *lhs, *rhs, DivOp::SRem)?;
                }
                _ => {
                    if func.target_features.bmi1()
                        && inst_idx + 1 < block.insts.len()
                        && try_emit_not_and_fold(
                            &mut asm,
                            inst,
                            &block.insts[inst_idx + 1],
                            &use_counts,
                            assignment,
                        )?
                    {
                        required_image_features |= super::features::IMAGE_FEATURE_BMI1;
                        inst_idx += 2;
                        continue;
                    }
                    if inst_idx + 1 < block.insts.len()
                        && try_emit_load_fold(
                            &mut asm,
                            inst,
                            &block.insts[inst_idx + 1],
                            &use_counts,
                            assignment,
                            func,
                            spill_register_cache,
                        )?
                    {
                        inst_idx += 2;
                        continue;
                    }
                    let continuation_label = fallthrough_continuation
                        .filter(|(instruction, _)| *instruction == inst_idx)
                        .map(|(_, label)| label);
                    let bound_continuation = if let Some(index) = continuation_label {
                        emit_inst(
                            &mut asm,
                            inst,
                            assignment,
                            func,
                            &constant_table_labels,
                            spill_register_cache,
                            Some(block_labels.label_mut(index)),
                        )?
                    } else {
                        emit_inst(
                            &mut asm,
                            inst,
                            assignment,
                            func,
                            &constant_table_labels,
                            spill_register_cache,
                            None,
                        )?
                    };
                    if let (true, Some(index)) = (bound_continuation, continuation_label) {
                        block_labels.mark_bound(index);
                    }
                }
            }
            inst_idx += 1;
        }
    }

    // ── Epilogue ──
    if !epilogue_emitted {
        if func.region_entry {
            asm.set_label(&mut epilogue_label)?;
            if context.align_region_calls {
                asm.add(rsp, 8)?;
            }
            asm.ret()?;
        } else {
            emit_epilogue(
                &mut asm,
                &arena,
                context,
                state_base,
                stack_arena,
                tick_loop,
                &mut tick_loop_success_label,
                &mut epilogue_label,
            )?;
        }
    }
    if call_trap_used {
        // A broken call-stack contract is a defect of the producer, not a
        // simulation error: stop as Cranelift's trap does.
        asm.set_label(&mut call_trap)?;
        asm.ud2()?;
    }

    // The clean path of a bank of sparse memories is just a sequence
    // of summary tests. Its write loops return to those same tests.
    memory::emit_sparse_writes(&mut asm)?;

    // Keep immutable lookup and dispatch data out of every control-flow path.
    // Jump tables contain signed offsets from their own table base, preserving
    // relocatability when the complete code image is copied into JIT memory.
    for block in &func.blocks {
        for (instruction, inst) in block.insts.iter().enumerate() {
            let MInst::JumpTable { targets, .. } = inst else {
                continue;
            };
            let label = jump_table_labels
                .get_mut(&(block.id, instruction))
                .expect("every jump table has an assembler label");
            asm.set_label(label)?;
            asm.dd(&vec![0u32; targets.len()])?;
        }
    }

    // Keep immutable lookup data out of every control-flow path. Table
    // addresses are encoded RIP-relatively, so the resulting code remains
    // relocatable when copied into executable memory by the JIT.
    for (label, table) in constant_table_labels.iter_mut().zip(func.constant_tables()) {
        asm.set_label(label)?;
        asm.dq(table)?;
    }

    if !overrides.skip_shorten {
        shorten_absolute_moves(&mut asm)?;
    }
    let need_label_ips = !overrides.skip_block_offsets
        || cold_split_label.is_some()
        || !jump_table_labels.is_empty()
        || !constant_table_labels.is_empty();
    let encoder_options = if need_label_ips {
        BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS
    } else {
        BlockEncoderOptions::NONE
    };
    let mut result = asm.assemble_options(0x0, encoder_options)?;
    let first_data_label = jump_table_labels
        .values()
        .chain(constant_table_labels.iter())
        .min_by_key(|label| result.label_ip(label).unwrap_or(u64::MAX));
    let text_size = if let Some(label) = first_data_label {
        usize::try_from(result.label_ip(label).map_err(|error| {
            EmitInputError::new(
                "EMIT.CONSTANT_TABLE_LABEL_IP",
                None,
                None,
                None,
                format!("failed to resolve native constant-table label: {error}"),
            )
        })?)
        .map_err(|_| {
            EmitInputError::new(
                "EMIT.CONSTANT_TABLE_LABEL_IP",
                None,
                None,
                None,
                "native text size exceeds usize",
            )
        })?
    } else {
        result.inner.code_buffer.len()
    };
    let hot_text_size = if let Some(ref label) = cold_split_label {
        result
            .label_ip(label)
            .ok()
            .and_then(|ip| usize::try_from(ip).ok())
            .unwrap_or(text_size)
    } else {
        text_size
    };
    let (block_offsets, block_ips) = if !overrides.skip_block_offsets {
        let mut offsets = Vec::with_capacity(func.blocks.len());
        for block in &func.blocks {
            let label = block_labels.label(block.id)?;
            let ip = result.label_ip(&label).map_err(|error| {
                EmitInputError::new(
                    "EMIT.BLOCK_LABEL_IP",
                    Some(block.id),
                    None,
                    None,
                    format!("failed to resolve native block label: {error}"),
                )
            })?;
            offsets.push((block.id, ip));
        }
        let ips = if jump_table_labels.is_empty() {
            HashMap::default()
        } else {
            offsets.iter().copied().collect::<HashMap<_, _>>()
        };
        (offsets, ips)
    } else if !jump_table_labels.is_empty() {
        let mut ips = HashMap::default();
        for block in &func.blocks {
            for inst in &block.insts {
                let MInst::JumpTable { targets, .. } = inst else {
                    continue;
                };
                for &target in targets {
                    if ips.contains_key(&target) {
                        continue;
                    }
                    let label = block_labels.label(target)?;
                    let ip = result.label_ip(&label).map_err(|error| {
                        EmitInputError::new(
                            "EMIT.BLOCK_LABEL_IP",
                            Some(target),
                            None,
                            None,
                            format!("failed to resolve native block label: {error}"),
                        )
                    })?;
                    ips.insert(target, ip);
                }
            }
        }
        (Vec::new(), ips)
    } else {
        (Vec::new(), HashMap::default())
    };
    for block in &func.blocks {
        for (instruction, inst) in block.insts.iter().enumerate() {
            let MInst::JumpTable { targets, .. } = inst else {
                continue;
            };
            let label = &jump_table_labels[&(block.id, instruction)];
            let table_ip = result.label_ip(label).map_err(|error| {
                EmitInputError::new(
                    "EMIT.JUMP_TABLE_LABEL_IP",
                    Some(block.id),
                    Some(instruction),
                    None,
                    format!("failed to resolve jump-table label: {error}"),
                )
            })?;
            let table_offset = usize::try_from(table_ip).map_err(|_| {
                EmitInputError::new(
                    "EMIT.JUMP_TABLE_OFFSET",
                    Some(block.id),
                    Some(instruction),
                    None,
                    "jump-table offset exceeds usize",
                )
            })?;
            for (index, target) in targets.iter().enumerate() {
                let target_ip = block_ips[target];
                let relative = i64::try_from(target_ip)
                    .expect("assembler block offset fits i64")
                    .checked_sub(i64::try_from(table_ip).expect("assembler table offset fits i64"))
                    .and_then(|offset| i32::try_from(offset).ok())
                    .ok_or_else(|| {
                        EmitInputError::new(
                            "EMIT.JUMP_TABLE_TARGET_RANGE",
                            Some(block.id),
                            Some(instruction),
                            None,
                            format!("jump-table target {target} exceeds signed 32-bit reach"),
                        )
                    })?;
                let entry = table_offset + index * 4;
                result.inner.code_buffer[entry..entry + 4].copy_from_slice(&relative.to_le_bytes());
            }
        }
    }
    Ok(EmitResult {
        code: result.inner.code_buffer,
        text_size,
        hot_text_size,
        frame_size: spill_frame_size,
        // A function unit's arena is on the machine stack.
        required_state_size: if context.frame.is_some() {
            u32::try_from(state_size).map_err(|_| {
                EmitInputError::new(
                    "EMIT.NATIVE_ARENA_RANGE",
                    None,
                    None,
                    None,
                    "simulation-state size exceeds u32",
                )
            })?
        } else {
            arena.total_size
        },
        block_offsets,
        required_image_features,
        region_entry_offset: None,
    })
}

/// Re-encode oversized `iced_x86` encodings into compact equivalent forms
/// without changing instruction count or order (preserving all labels):
///
/// 1. `mov` between AL/AX/EAX/RAX and an absolute address (`moffs`) -> ModRM/SIB
///    32-bit displacement (-2 bytes on segment-based state accesses).
/// 2. `movabs r64, imm64` whose immediate fits in sign-extended `i32` ->
///    `mov r/m64, imm32` (7 bytes vs 10 bytes).
/// 3. `EAX`/`RAX` 5-byte/6-byte `imm32` ALU/CMP forms (`add`/`sub`/`and`/`or`/
///    `xor`/`cmp`) whose immediate fits in sign-extended `i8` -> 3-byte/4-byte
///    `rm32, imm8` / `rm64, imm8` forms (-2 bytes each).
fn shorten_absolute_moves(asm: &mut EmitAssembler) -> Result<(), iced_x86::IcedError> {
    use iced_x86::{Code, Instruction, MemoryOperand, Register};
    for instruction in asm.take_instructions() {
        let code = instruction.code();
        if code == Code::Mov_r64_imm64 {
            if let Ok(imm32) = i32::try_from(instruction.immediate64() as i64) {
                let mut shortened =
                    Instruction::with2(Code::Mov_rm64_imm32, instruction.op0_register(), imm32)?;
                shortened.set_ip(instruction.ip());
                asm.add_instruction(shortened)?;
                continue;
            }
            asm.add_instruction(instruction)?;
            continue;
        }
        let short_imm8 = match code {
            Code::Add_EAX_imm32 => Some((Code::Add_rm32_imm8, instruction.immediate32() as i32)),
            Code::Sub_EAX_imm32 => Some((Code::Sub_rm32_imm8, instruction.immediate32() as i32)),
            Code::And_EAX_imm32 => Some((Code::And_rm32_imm8, instruction.immediate32() as i32)),
            Code::Or_EAX_imm32 => Some((Code::Or_rm32_imm8, instruction.immediate32() as i32)),
            Code::Xor_EAX_imm32 => Some((Code::Xor_rm32_imm8, instruction.immediate32() as i32)),
            Code::Cmp_EAX_imm32 => Some((Code::Cmp_rm32_imm8, instruction.immediate32() as i32)),
            Code::Add_RAX_imm32 => {
                Some((Code::Add_rm64_imm8, instruction.immediate32to64() as i32))
            }
            Code::Sub_RAX_imm32 => {
                Some((Code::Sub_rm64_imm8, instruction.immediate32to64() as i32))
            }
            Code::And_RAX_imm32 => {
                Some((Code::And_rm64_imm8, instruction.immediate32to64() as i32))
            }
            Code::Or_RAX_imm32 => Some((Code::Or_rm64_imm8, instruction.immediate32to64() as i32)),
            Code::Xor_RAX_imm32 => {
                Some((Code::Xor_rm64_imm8, instruction.immediate32to64() as i32))
            }
            Code::Cmp_RAX_imm32 => {
                Some((Code::Cmp_rm64_imm8, instruction.immediate32to64() as i32))
            }
            _ => None,
        };
        if let Some((short_code, imm32)) = short_imm8 {
            if i8::try_from(imm32).is_ok() {
                let mut shortened =
                    Instruction::with2(short_code, instruction.op0_register(), imm32)?;
                shortened.set_ip(instruction.ip());
                asm.add_instruction(shortened)?;
                continue;
            }
            asm.add_instruction(instruction)?;
            continue;
        }
        let (code, load) = match code {
            Code::Mov_AL_moffs8 => (Code::Mov_r8_rm8, true),
            Code::Mov_AX_moffs16 => (Code::Mov_r16_rm16, true),
            Code::Mov_EAX_moffs32 => (Code::Mov_r32_rm32, true),
            Code::Mov_RAX_moffs64 => (Code::Mov_r64_rm64, true),
            Code::Mov_moffs8_AL => (Code::Mov_rm8_r8, false),
            Code::Mov_moffs16_AX => (Code::Mov_rm16_r16, false),
            Code::Mov_moffs32_EAX => (Code::Mov_rm32_r32, false),
            Code::Mov_moffs64_RAX => (Code::Mov_rm64_r64, false),
            _ => {
                asm.add_instruction(instruction)?;
                continue;
            }
        };
        let Ok(displacement) = i32::try_from(instruction.memory_displacement64()) else {
            asm.add_instruction(instruction)?;
            continue;
        };
        // A displacement size of 8 keeps 64-bit addressing; 4 would select
        // 32-bit addressing and an address-size prefix for the same
        // sign-extended disp32 encoding.
        let memory = MemoryOperand::new(
            Register::None,
            Register::None,
            1,
            i64::from(displacement),
            8,
            false,
            instruction.segment_prefix(),
        );
        let mut shortened = if load {
            Instruction::with2(code, instruction.op0_register(), memory)?
        } else {
            Instruction::with2(code, memory, instruction.op1_register())?
        };
        shortened.set_ip(instruction.ip());
        asm.add_instruction(shortened)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
