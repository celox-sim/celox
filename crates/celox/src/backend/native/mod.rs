pub mod backend;
mod code_bytes;
mod compile_resources;
#[cfg(target_os = "linux")]
mod executable_mapping;
mod image_file;
mod lanes;
#[path = "pgo.rs"]
pub(crate) mod online_pgo;
pub(crate) mod parallel_jit;
mod runtime_image;
pub(crate) mod speculative_2s;
pub use backend::{
    InitialMemoryFileReport, NativeBackend, NativeCodeEntry, NativeExecutionTiming,
    NativeProgramImage, SharedNativeCode,
};
#[cfg(any(
    feature = "arm64-codegen",
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
))]
pub use celox_backend_arm64::{jit_mem, scalar as emit};
pub use celox_backend_x86::native::*;
pub use image_file::{AppendedNativeImage, NativeImageArchitecture, NativeImageContainerError};
pub use parallel_jit::Tier3ParallelStats;
pub use runtime_image::{NativeProgramInstance, NativeProgramLoadError, NativeSignalIdentity};
pub use speculative_2s::Speculative2sStats;

/// Maximum host feature bitmask required by native images compiled for `cpu`.
pub fn target_image_feature_bits(cpu: crate::NativeTargetCpu) -> u8 {
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    {
        celox_backend_x86::native::features::target_image_feature_bits(cpu)
    }
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    {
        let _ = cpu;
        0
    }
}
