//! x86-64 backend pipeline: SIR → MIR → allocation → machine code.

#[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
pub mod emit;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub mod features;
// Used by x86-64 emission only.
#[cfg_attr(
    not(any(target_arch = "x86_64", feature = "cross-codegen")),
    allow(dead_code)
)]
pub mod function_unit;
pub mod isel;
#[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
pub mod jit_mem;
pub mod memory_effect;
pub mod mir;
pub mod mir_legalize;
pub mod mir_opt;
pub mod mir_verify;
#[cfg(any(target_arch = "x86_64", feature = "cross-codegen"))]
pub mod pgo;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub mod regalloc;
#[cfg(target_arch = "x86_64")]
#[doc(hidden)]
pub mod scalar_driver;
pub mod scalar_pipeline;
#[cfg(test)]
#[path = "../../../../../conformance/optimizer/smt.rs"]
mod smt;
mod sparse_write_state;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub mod ssa_destroy;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub mod x86_slp;
