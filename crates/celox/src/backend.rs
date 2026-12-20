#[cfg(feature = "host-runtime")]
pub(crate) mod compile_cancel;
#[cfg(all(feature = "host-runtime", hotspot_jit))]
pub(crate) mod hotspot;
#[cfg(feature = "host-runtime")]
pub(crate) mod interp;
#[cfg(feature = "host-runtime")]
pub(crate) mod lanes;
#[cfg(feature = "host-runtime")]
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
#[cfg(feature = "host-runtime")]
pub(crate) use celox_runtime::RuntimeEventBuffer;
pub use celox_runtime::SimulatorErrorCode;
pub use memory_layout::{LayoutRequirements, MemoryLayout, MemoryLayoutMode, get_byte_size};
pub use traits::{EventHandle, SimBackend};

/// Consume the first recorded failure of a heap operation, preserving the
/// same runtime diagnostic for generated code and direct interpretation.
#[cfg(feature = "host-runtime")]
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

/// Trigger instructions use the semantic event order. Every execution engine
/// must assign those same IDs rather than enumerating hash-map keys.
#[cfg(feature = "host-runtime")]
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
