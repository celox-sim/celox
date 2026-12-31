mod bit_copy;
mod bit_permutation;
mod cfg;
mod constants;
mod gvn;
mod masks;
mod memory;
mod memory_forward;
mod post_regalloc;
mod selection;

use super::gvn::{GvnMemoryVariable, GvnMemoryVersion, compute_gvn_load_versions};
use super::memory_forward::{AvailableStores, clamped_key_range, find_best_covering_value};
use super::selection::select_values;
use super::*;

fn make_func(insts: Vec<MInst>, vreg_count: u32) -> MFunction {
    let mut vregs = VRegAllocator::new();
    for _ in 0..vreg_count {
        vregs.alloc();
    }
    let spill_descs = (0..vreg_count).map(|_| SpillDesc::transient()).collect();
    let mut func = MFunction::new(vregs, spill_descs);
    let mut block = MBlock::new(BlockId(0));
    block.insts = insts;
    func.push_block(block);
    func
}

#[cfg(target_arch = "x86_64")]
pub(super) fn run_frame_load(mut func: MFunction, index: i64) -> u8 {
    use crate::native::{emit, jit_mem::JitCode, regalloc};
    type Function = unsafe extern "sysv64" fn(*mut u8, *mut u8) -> i64;

    assert!(func.frame_window.is_some());
    func.verify_result().unwrap();
    let allocation = regalloc::run_regalloc(&mut func).unwrap();
    let emitted = emit::emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = [0x35u8; 256];
    state[..8].copy_from_slice(&index.to_le_bytes());
    state[8] = 0;
    let mut frame = [0x7au8; 192];
    // SAFETY: A function unit receives the state and frame pointers in
    // RDI and RSI. Both buffers also cover a misdirected access, with
    // 64 bytes of padding on either side of the frame.
    let status = unsafe {
        let run = std::mem::transmute::<*const u8, Function>(jit.entry_ptr(0).unwrap());
        run(state.as_mut_ptr(), frame.as_mut_ptr().add(64))
    };
    assert_eq!(status, 0);
    state[8]
}
