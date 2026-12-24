use celox_sir::verify::SirVerifyError;
use celox_slt::{SLTNodeFactsError, scheduler::SchedulerError};
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct SourceLocation {
    pub path: String,
    /// Shared file contents: per-variable locations must not copy whole files.
    pub text: std::sync::Arc<str>,
    pub span: miette::SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoweringPhase {
    FfLowering,
    CombLowering,
    SimulatorParser,
}

impl std::fmt::Display for LoweringPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FfLowering => write!(f, "FF lowering"),
            Self::CombLowering => write!(f, "comb lowering"),
            Self::SimulatorParser => write!(f, "simulator parser"),
        }
    }
}

fn format_unsupported(feature: &str, detail: &str, issue: u32) -> String {
    if detail.starts_with("Unsupported ") {
        format!("{detail} [tracking issue #{issue}]")
    } else if detail.is_empty() {
        format!("Unsupported {feature} [tracking issue #{issue}]")
    } else {
        format!("Unsupported {feature}: {detail} [tracking issue #{issue}]")
    }
}

fn format_illegal_context(feature: &str, detail: &str) -> String {
    if feature == "SystemVerilog analysis" || detail.contains(feature) {
        detail.to_string()
    } else if detail.is_empty() {
        feature.to_string()
    } else {
        format!("{feature}: {detail}")
    }
}

#[derive(Error, Debug)]
pub enum ParserError {
    #[error("process requires timed simulation")]
    ProcessRequiresSimulation(celox_design::ProcessOrigin),
    #[error(transparent)]
    Scheduler(SchedulerError<String>),
    #[error("{error}")]
    SchedulerWithLocation {
        error: SchedulerError<String>,
        source_locations: Vec<SourceLocation>,
    },
    #[error("{}", format_unsupported(.feature, .detail, *.issue))]
    Unsupported {
        issue: u32,
        phase: LoweringPhase,
        feature: &'static str,
        detail: String,
        source_location: Option<SourceLocation>,
    },
    #[error("{}", format_illegal_context(.feature, .detail))]
    IllegalContext {
        feature: &'static str,
        detail: String,
        source_location: Option<SourceLocation>,
    },
    #[error("Invalid memory file input: {detail}")]
    MemoryFile {
        detail: String,
        source_location: Option<SourceLocation>,
    },
    #[error(
        "DPI-C imports linked to `{name}` have different prototypes: `{first}` and `{second}` \
         (IEEE 1800-2023 35.5.4)"
    )]
    ExternSignatureMismatch {
        name: String,
        first: String,
        second: String,
    },
    #[error("Top module `{name}` not found")]
    TopNotFound { name: String },
    #[error("Top module `{name}` is generic and cannot be used as a top-level module")]
    GenericTop { name: String },
    #[error("External module `{name}` was not supplied")]
    MissingExternalModule {
        name: String,
        source_location: Option<SourceLocation>,
    },
    #[error("SIR verification failed {phase} in {group} unit {unit}: {error}")]
    SirVerify {
        phase: &'static str,
        group: &'static str,
        unit: usize,
        #[source]
        error: SirVerifyError,
    },
    #[error("SLT verification failed {phase}: {error}")]
    SltVerify {
        phase: &'static str,
        #[source]
        error: SLTNodeFactsError,
    },
    #[error("SLT construction failed: {0}")]
    SltConstruction(#[from] SLTNodeFactsError),
}

impl ParserError {
    pub fn unsupported(
        issue: u32,
        phase: LoweringPhase,
        feature: &'static str,
        detail: impl Into<String>,
        source_location: Option<SourceLocation>,
    ) -> Self {
        Self::Unsupported {
            issue,
            phase,
            feature,
            detail: detail.into(),
            source_location,
        }
    }

    pub fn illegal_context(
        feature: &'static str,
        detail: impl Into<String>,
        source_location: Option<SourceLocation>,
    ) -> Self {
        Self::IllegalContext {
            feature,
            detail: detail.into(),
            source_location,
        }
    }
}
