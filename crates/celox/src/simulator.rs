mod builder;
#[cfg(feature = "host-runtime")]
pub(crate) mod checkpoint;
mod error;
pub(crate) mod format;
pub(crate) mod heap;
pub(crate) mod mixed;
mod pure_requests;
#[cfg(feature = "host-runtime")]
mod state_file;
pub(crate) mod stochastic;
pub(crate) mod vcd;

#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub use builder::NativeCompilation;
#[cfg(feature = "host-runtime")]
pub use builder::{DeadStorePolicy, SimulatorBuilder, SimulatorOptions, TierPromotion};
pub use builder::{
    compile_frontend_to_sir, compile_to_sir, compile_to_sir_with_diagnostic_policy,
    compile_to_sir_with_latch_policy,
};
pub use builder::{
    compile_mixed_to_sir, compile_mixed_to_sir_with_diagnostic_policy, compile_sv_to_sir,
    compile_sv_to_sir_with_diagnostic_policy,
};
#[cfg(feature = "host-runtime")]
pub use checkpoint::{Checkpoint, CheckpointError, StateImage};
pub use error::render_diagnostic;
pub use error::{CodegenError, CompilationWarning, SimulatorError, SimulatorErrorKind};
#[cfg(feature = "host-runtime")]
pub use state_file::{StateError, StateMismatch, StateSchema};

mod deferred_queues;
#[cfg(feature = "host-runtime")]
mod host;
pub(crate) mod runtime_events;
mod timed_interp;

#[cfg(feature = "host-runtime")]
pub use host::*;
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) use runtime_events::runtime_event_write_seq_for_backend;
pub use runtime_events::{
    Report, RuntimeEvent, RuntimeFormatContext, collect_runtime_events_for_backend,
};
pub use timed_interp::TimedInterpExecutor;

/// Human-readable diagnostics are separate from the byte-exact event payload.
pub(crate) fn message_diagnostic(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.escape_ascii().to_string(),
    }
}

#[cfg(feature = "host-runtime")]
pub(crate) use host::native_io;
