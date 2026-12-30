#[cfg(feature = "host-runtime")]
pub(crate) mod compile_cancel;
#[cfg(all(feature = "host-runtime", hotspot_jit))]
pub(crate) mod hotspot;
#[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
pub(crate) mod interp;
#[cfg(feature = "host-runtime")]
pub(crate) mod lanes;
#[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
pub(crate) mod memory_image;
pub(crate) mod memory_layout;
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) mod native;
#[cfg(feature = "cranelift")]
mod runtime;
#[cfg(feature = "host-runtime")]
pub(crate) mod tiered;
pub use celox_backend_wasm as wasm_codegen;
pub use celox_runtime::backend as traits;
#[cfg(feature = "wasm-runtime")]
pub mod wasm_runtime;
pub(crate) use celox_runtime::RuntimeEventBuffer;
pub use celox_runtime::SimulatorErrorCode;
pub use memory_layout::{LayoutRequirements, MemoryLayout, MemoryLayoutMode, get_byte_size};
pub use traits::{EventHandle, SimBackend};

/// Consume the first recorded failure of a heap operation, preserving the
/// same runtime diagnostic for generated code and direct interpretation.
#[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
pub(crate) fn take_heap_fault(heap: &mut celox_heap::Heap) -> Result<(), SimulatorErrorCode> {
    match heap.take_fault() {
        None => Ok(()),
        Some(fault) => Err(SimulatorErrorCode::Runtime {
            message: fault.to_string(),
            signals: Vec::new(),
        }),
    }
}

#[cfg(feature = "host-runtime")]
mod host {
    #[cfg(hotspot_jit)]
    pub use super::hotspot::HotspotStats;
    pub use super::interp::InterpBackend;
    #[cfg(feature = "cranelift")]
    pub use super::runtime::{EventRef, JitBackend, SharedJitCode};
    pub use super::tiered::{
        TierTransition, TieredBackend, TieredCompileKind, TieredCompileStage, TieredExecutionStats,
        TieredExecutionTier, TieredExecutionTiming, TieredPromotionStatus,
    };
    pub use celox_backend_common::cranelift_options::{
        CraneliftDiagnostics, CraneliftOptLevel, CraneliftOptions, RegallocAlgorithm,
    };
    #[cfg(feature = "cranelift")]
    pub(crate) use celox_backend_cranelift::JitEngine;

    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub use celox_backend_x86::{
        NativeDiagnostics, NativeDumpOptions, NativeFunctions, X86BackendOptions,
    };
}

#[cfg(feature = "host-runtime")]
pub use host::*;

#[cfg(not(feature = "host-runtime"))]
pub use self::interp::InterpBackend;

/// Trigger instructions use the semantic event order. Every execution engine
/// must assign those same IDs rather than enumerating hash-map keys.
fn event_ids(
    program: &crate::ir::LaidOutProgram,
) -> (
    crate::HashMap<crate::ir::AbsoluteAddr, usize>,
    Vec<crate::ir::AbsoluteAddr>,
) {
    let addresses = crate::edge_plans::event_addresses(program);
    let ids = addresses
        .iter()
        .copied()
        .enumerate()
        .map(|(id, address)| (address, id))
        .collect();
    (ids, addresses)
}

/// Zero unused high padding bits in four-state value and mask planes so
/// whole-object native loads and byte-exact settle checks see canonical
/// padding across interpreter, native, and tiered handoffs.
pub(crate) fn canonicalize_four_state_padding(bytes: &mut [u8], layout: &MemoryLayout) {
    if !layout.four_state {
        return;
    }
    let len = bytes.len();
    let mut mask_region = |addr: &crate::ir::AbsoluteAddr, offset: usize| {
        if !layout.is_4states.get(addr).copied().unwrap_or(false) {
            return;
        }
        if let Some(array) = layout.unpacked_arrays.get(addr) {
            let plane = array.plane_size;
            if plane == 0 || offset + 2 * plane > len {
                return;
            }
            let used_bytes = array.element_width.div_ceil(8);
            let partial_byte = !array.element_width.is_multiple_of(8) && used_bytes > 0;
            let stride_pad = used_bytes < array.element_stride;
            let tail_start = array.element_count * array.element_stride;
            if !partial_byte && !stride_pad && tail_start >= plane {
                return;
            }
            let top_mask = if partial_byte {
                (1u8 << (array.element_width % 8)) - 1
            } else {
                0xff
            };
            for plane_base in [offset, offset + plane] {
                if partial_byte || stride_pad {
                    for elem in 0..array.element_count {
                        let base = plane_base + elem * array.element_stride;
                        if partial_byte {
                            bytes[base + used_bytes - 1] &= top_mask;
                        }
                        if stride_pad {
                            bytes[base + used_bytes..base + array.element_stride].fill(0);
                        }
                    }
                }
                if tail_start < plane {
                    bytes[plane_base + tail_start..plane_base + plane].fill(0);
                }
            }
            return;
        }
        let Some(&width) = layout.widths.get(addr) else {
            return;
        };
        if width == 0 || width.is_multiple_of(8) {
            return;
        }
        let plane = layout.plane_size(addr);
        if plane == 0 || offset + 2 * plane > len {
            return;
        }
        let top_mask = (1u8 << (width % 8)) - 1;
        bytes[offset + plane - 1] &= top_mask;
        bytes[offset + 2 * plane - 1] &= top_mask;
    };
    for (addr, &offset) in &layout.offsets {
        mask_region(addr, offset);
    }
    for (addr, &rel_offset) in &layout.working_offsets {
        mask_region(addr, layout.working_base_offset + rel_offset);
    }
}
