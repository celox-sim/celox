//! Source-language-independent symbolic lowering and scheduling.

pub mod direct;
mod error;
pub mod memory_file;
pub mod process;
mod sdk;
pub mod shared;
pub mod symbolic;
pub mod tasks;
mod trace;
pub mod watch;

pub use error::{LoweringPhase, ParserError, SourceLocation};
pub use sdk::{
    FrontendArtifactError, LoweredFrontendArtifact, lower_frontend_artifact,
    lower_frontend_artifact_direct,
};
pub use shared::{
    EventWriteHints, FrontendLookup, InstancePath, ScheduledRtl, ScheduledRtlOutput, SourceAddr,
    SourceVarId, VariableInfo, VariableKind,
};
pub use trace::{FrontendTrace, FrontendTraceOptions, TraceSimModule};

pub use symbolic::flattening;
pub use symbolic::parallel::{ParallelScheduleOptions, SettlePartitionMode};

pub(crate) type HashMap<K, V> = fxhash::FxHashMap<K, V>;
pub(crate) type HashSet<T> = fxhash::FxHashSet<T>;
