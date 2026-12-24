use celox_sir::verify::SirVerifyError;
use celox_slt::{SLTNodeFactsError, scheduler::SchedulerError};
use thiserror::Error;
use veryl_analyzer::multi_sources::{MultiSources, Source};
use veryl_parser::token_range::TokenRange;

/// Source location information for rich error diagnostics.
#[derive(Debug, Clone)]
pub struct SourceLocation {
    pub source: MultiSources,
    pub span: miette::SourceSpan,
}

impl SourceLocation {
    pub fn from_token(token: &TokenRange) -> Self {
        let path = token.beg.source.to_string();
        let text = token.beg.source.get_text();
        Self {
            source: MultiSources {
                sources: vec![Source::new(path, text)],
            },
            span: token.into(),
        }
    }

    fn path(&self) -> Option<&str> {
        self.source
            .sources
            .first()
            .map(|source| source.path.as_str())
    }
}

impl From<celox_frontend_core::SourceLocation> for SourceLocation {
    fn from(location: celox_frontend_core::SourceLocation) -> Self {
        Self {
            source: MultiSources {
                sources: vec![Source::new(location.path, location.text.to_string())],
            },
            span: location.span,
        }
    }
}

impl From<celox_frontend_core::LoweringPhase> for LoweringPhase {
    fn from(phase: celox_frontend_core::LoweringPhase) -> Self {
        match phase {
            celox_frontend_core::LoweringPhase::FfLowering => Self::FfLowering,
            celox_frontend_core::LoweringPhase::CombLowering => Self::CombLowering,
            celox_frontend_core::LoweringPhase::SimulatorParser => Self::SimulatorParser,
        }
    }
}

/// Celox-specific source diagnostics produced after Veryl analysis but before
/// source identities are discarded by lowering.
#[derive(Error, Debug, Clone)]
pub enum FrontendDiagnostic {
    #[error("latch inference inside always_comb: assignments retain their previous values")]
    InferredLatch {
        source_location: SourceLocation,
        /// Two-state lowering completed the process's binary cases, so it
        /// retains nothing. Only absorbs duplicate upstream coverage warnings
        /// and is dropped afterwards; a retaining process never sets it.
        proven_binary_combinational: bool,
    },

    #[error("Array literal side-effect evaluation count is undefined: {detail}")]
    UndefinedArrayLiteralEvaluationCount {
        detail: String,
        source_location: SourceLocation,
    },

    #[error("Function output copy-out order is unspecified: {detail}")]
    UnspecifiedOutputCopyOrder {
        detail: String,
        source_location: SourceLocation,
    },

    #[error("Loop continuation bound is not stable: {detail}")]
    MutableForBound {
        detail: String,
        source_location: SourceLocation,
    },

    #[error("Loop continuation bound may change while simulation time advances: {detail}")]
    TimeAdvancingForBound {
        detail: String,
        source_location: SourceLocation,
    },

    #[error("Unable to prove that the loop continuation bound remains unchanged: {detail}")]
    UnknownForBoundEffect {
        detail: String,
        source_location: SourceLocation,
    },
}

impl FrontendDiagnostic {
    pub(crate) fn inferred_latch(token: &TokenRange, proven_binary_combinational: bool) -> Self {
        Self::InferredLatch {
            source_location: SourceLocation::from_token(token),
            proven_binary_combinational,
        }
    }

    pub fn proven_binary_combinational(&self) -> bool {
        matches!(
            self,
            Self::InferredLatch {
                proven_binary_combinational: true,
                ..
            }
        )
    }

    pub fn same_site(&self, other: &Self) -> bool {
        let a = self.source_location();
        let b = other.source_location();
        std::mem::discriminant(self) == std::mem::discriminant(other)
            && self.proven_binary_combinational() == other.proven_binary_combinational()
            && a.path() == b.path()
            && a.span == b.span
    }

    /// Coverage warnings for this same process are represented by inferred_latch.
    pub fn covers_uncovered_branch(&self, error: &veryl_analyzer::AnalyzerError) -> bool {
        let Self::InferredLatch {
            source_location, ..
        } = self
        else {
            return false;
        };
        let veryl_analyzer::AnalyzerError::UncoveredBranch {
            input,
            error_locations,
            ..
        } = error
        else {
            return false;
        };
        source_location.path() == input.sources.first().map(|source| source.path.as_str())
            && error_locations.iter().any(|span| {
                source_location.span.offset() <= span.offset()
                    && span.offset() + span.len()
                        <= source_location.span.offset() + source_location.span.len()
            })
    }

    pub fn undefined_array_literal_evaluation_count(
        token: &TokenRange,
        detail: impl Into<String>,
    ) -> Self {
        Self::UndefinedArrayLiteralEvaluationCount {
            detail: detail.into(),
            source_location: SourceLocation::from_token(token),
        }
    }

    pub fn unspecified_output_copy_order(token: &TokenRange, detail: impl Into<String>) -> Self {
        Self::UnspecifiedOutputCopyOrder {
            detail: detail.into(),
            source_location: SourceLocation::from_token(token),
        }
    }

    pub fn mutable_for_bound(token: &TokenRange, detail: impl Into<String>) -> Self {
        Self::MutableForBound {
            detail: detail.into(),
            source_location: SourceLocation::from_token(token),
        }
    }

    pub fn unknown_for_bound_effect(token: &TokenRange, detail: impl Into<String>) -> Self {
        Self::UnknownForBoundEffect {
            detail: detail.into(),
            source_location: SourceLocation::from_token(token),
        }
    }

    pub fn time_advancing_for_bound(token: &TokenRange, detail: impl Into<String>) -> Self {
        Self::TimeAdvancingForBound {
            detail: detail.into(),
            source_location: SourceLocation::from_token(token),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Self::MutableForBound { .. })
    }

    fn source_location(&self) -> &SourceLocation {
        match self {
            Self::InferredLatch {
                source_location, ..
            }
            | Self::UndefinedArrayLiteralEvaluationCount {
                source_location, ..
            }
            | Self::MutableForBound {
                source_location, ..
            }
            | Self::TimeAdvancingForBound {
                source_location, ..
            }
            | Self::UnknownForBoundEffect {
                source_location, ..
            }
            | Self::UnspecifiedOutputCopyOrder {
                source_location, ..
            } => source_location,
        }
    }
}

impl miette::Diagnostic for FrontendDiagnostic {
    fn code<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        Some(Box::new(match self {
            Self::UndefinedArrayLiteralEvaluationCount { .. } => {
                "undefined_array_literal_evaluation_count"
            }
            Self::UnspecifiedOutputCopyOrder { .. } => "unspecified_output_copy_order",
            Self::InferredLatch { .. } => "inferred_latch",
            Self::MutableForBound { .. } => "mutable_for_bound",
            Self::TimeAdvancingForBound { .. } => "time_advancing_for_bound",
            Self::UnknownForBoundEffect { .. } => "unknown_for_bound_effect",
        }))
    }

    fn severity(&self) -> Option<miette::Severity> {
        Some(if self.is_error() {
            miette::Severity::Error
        } else {
            miette::Severity::Warning
        })
    }

    fn help<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        Some(Box::new(match self {
            Self::InferredLatch { .. } => {
                "assign every output on every path, or configure diagnostics.inferred_latch as warn or allow"
            }
            Self::UndefinedArrayLiteralEvaluationCount { .. } => {
                "evaluate the expression into a temporary before the array literal, then use that value in default or repeat"
            }
            Self::UnspecifiedOutputCopyOrder { .. } => {
                "use distinct output destinations, then assign them to shared storage in the intended order after the call"
            }
            Self::MutableForBound { .. } => {
                "copy the bound to a value that is not modified by the loop body"
            }
            Self::TimeAdvancingForBound { .. } => {
                "copy the bound to a procedural let before entering the loop"
            }
            Self::UnknownForBoundEffect { .. } => {
                "avoid opaque or time-advancing calls in the loop, or make the bound independent of mutable state"
            }
        }))
    }

    fn source_code(&self) -> Option<&dyn miette::SourceCode> {
        Some(&self.source_location().source)
    }

    fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
        let location = self.source_location();
        let label = match self {
            Self::UndefinedArrayLiteralEvaluationCount { .. } => "effectful default or repeat item",
            Self::UnspecifiedOutputCopyOrder { .. } => "overlapping output arguments in this call",
            Self::InferredLatch { .. } => "retained assignment in this process",
            _ => "loop with an unstable continuation bound",
        };
        Some(Box::new(std::iter::once(
            miette::LabeledSpan::new_with_span(Some(label.to_string()), location.span),
        )))
    }
}

/// The compilation phase where an unsupported feature was encountered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoweringPhase {
    FfLowering,
    CombLowering,
    SimulatorParser,
}

impl std::fmt::Display for LoweringPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoweringPhase::FfLowering => write!(f, "FF lowering"),
            LoweringPhase::CombLowering => write!(f, "comb lowering"),
            LoweringPhase::SimulatorParser => write!(f, "simulator parser"),
        }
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

    #[error("Unsupported in {phase}: {feature} [tracking issue #{issue}] ({detail})")]
    Unsupported {
        issue: u32,
        phase: LoweringPhase,
        feature: &'static str,
        detail: String,
        source_location: Option<SourceLocation>,
    },

    #[error("Illegal in current context: {feature} ({detail})")]
    IllegalContext {
        feature: &'static str,
        detail: String,
        source_location: Option<SourceLocation>,
    },

    /// A violated invariant of the analyzer IR or of Celox itself. Valid
    /// source cannot produce this error; it indicates a compiler bug.
    #[error("Internal compiler error: {feature} ({detail})")]
    Internal {
        feature: &'static str,
        detail: String,
        source_location: Option<SourceLocation>,
    },

    #[error("External module `{name}` was not supplied")]
    MissingExternalModule {
        name: String,
        source_location: Option<SourceLocation>,
    },

    #[error("Invalid memory file input: {detail}")]
    MemoryFile {
        detail: String,
        source_location: Option<SourceLocation>,
    },

    #[error("Invalid argument binding for `{argument}` in call to function `{function}`: {detail}")]
    InvalidFunctionArgumentBinding {
        function: String,
        argument: String,
        detail: String,
        source_location: Option<SourceLocation>,
    },

    #[error(
        "Unresolved type width for variable `{variable}` in module `{module}`: \
             width cannot be determined at compile time (type: {typ})"
    )]
    UnresolvedWidth {
        module: String,
        variable: String,
        typ: String,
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

    #[error("Top module `{name}` not found in IR")]
    TopNotFound { name: String },

    #[error("Top module `{name}` is generic and cannot be used as a top-level module")]
    GenericTop { name: String },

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

impl From<celox_frontend_core::ParserError> for ParserError {
    fn from(error: celox_frontend_core::ParserError) -> Self {
        use celox_frontend_core::ParserError as CoreError;
        match error {
            CoreError::Scheduler(error) => Self::Scheduler(error),
            CoreError::SchedulerWithLocation {
                error,
                source_locations,
            } => Self::SchedulerWithLocation {
                error,
                source_locations: source_locations.into_iter().map(Into::into).collect(),
            },
            CoreError::Unsupported {
                issue,
                phase,
                feature,
                detail,
                source_location,
            } => Self::Unsupported {
                issue,
                phase: phase.into(),
                feature,
                detail,
                source_location: source_location.map(Into::into),
            },
            CoreError::IllegalContext {
                feature,
                detail,
                source_location,
            } => Self::IllegalContext {
                feature,
                detail,
                source_location: source_location.map(Into::into),
            },
            CoreError::MemoryFile {
                detail,
                source_location,
            } => Self::MemoryFile {
                detail,
                source_location: source_location.map(Into::into),
            },
            CoreError::ExternSignatureMismatch {
                name,
                first,
                second,
            } => Self::ExternSignatureMismatch {
                name,
                first,
                second,
            },
            CoreError::ProcessRequiresSimulation(origin) => Self::ProcessRequiresSimulation(origin),
            CoreError::TopNotFound { name } => Self::TopNotFound { name },
            CoreError::GenericTop { name } => Self::GenericTop { name },
            CoreError::MissingExternalModule {
                name,
                source_location,
            } => Self::MissingExternalModule {
                name,
                source_location: source_location.map(Into::into),
            },
            CoreError::SirVerify {
                phase,
                group,
                unit,
                error,
            } => Self::SirVerify {
                phase,
                group,
                unit,
                error,
            },
            CoreError::SltVerify { phase, error } => Self::SltVerify { phase, error },
            CoreError::SltConstruction(error) => Self::SltConstruction(error),
        }
    }
}

impl ParserError {
    pub fn unsupported(
        issue: u32,
        phase: LoweringPhase,
        feature: &'static str,
        detail: impl Into<String>,
        token: Option<&TokenRange>,
    ) -> Self {
        ParserError::Unsupported {
            issue,
            phase,
            feature,
            detail: detail.into(),
            source_location: token.map(SourceLocation::from_token),
        }
    }

    pub fn illegal_context(
        feature: &'static str,
        detail: impl Into<String>,
        token: Option<&TokenRange>,
    ) -> Self {
        ParserError::IllegalContext {
            feature,
            detail: detail.into(),
            source_location: token.map(SourceLocation::from_token),
        }
    }

    pub fn internal(
        feature: &'static str,
        detail: impl Into<String>,
        token: Option<&TokenRange>,
    ) -> Self {
        ParserError::Internal {
            feature,
            detail: detail.into(),
            source_location: token.map(SourceLocation::from_token),
        }
    }

    pub fn memory_file(detail: impl Into<String>, token: Option<&TokenRange>) -> Self {
        ParserError::MemoryFile {
            detail: detail.into(),
            source_location: token.map(SourceLocation::from_token),
        }
    }

    pub fn unresolved_width(
        module: &veryl_analyzer::ir::Module,
        var: &veryl_analyzer::ir::Variable,
        typ: impl Into<String>,
    ) -> Self {
        ParserError::UnresolvedWidth {
            module: module.name.to_string(),
            variable: var.path.to_string(),
            typ: typ.into(),
            source_location: Some(SourceLocation::from_token(&var.token)),
        }
    }

    pub fn invalid_function_argument_binding(
        function: impl Into<String>,
        argument: impl Into<String>,
        detail: impl Into<String>,
        token: Option<&TokenRange>,
    ) -> Self {
        ParserError::InvalidFunctionArgumentBinding {
            function: function.into(),
            argument: argument.into(),
            detail: detail.into(),
            source_location: token.map(SourceLocation::from_token),
        }
    }
}

impl miette::Diagnostic for ParserError {
    fn code<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        match self {
            ParserError::Unsupported { phase, .. } => Some(Box::new(format!(
                "unsupported_{}",
                match phase {
                    LoweringPhase::FfLowering => "ff_lowering",
                    LoweringPhase::CombLowering => "comb_lowering",
                    LoweringPhase::SimulatorParser => "simulator_parser",
                }
            ))),
            ParserError::IllegalContext { .. } => Some(Box::new("illegal_context")),
            ParserError::Internal { .. } => Some(Box::new("internal")),
            ParserError::MissingExternalModule { .. } => Some(Box::new("missing_external_module")),
            ParserError::MemoryFile { .. } => Some(Box::new("memory_file")),
            ParserError::InvalidFunctionArgumentBinding { .. } => {
                Some(Box::new("invalid_function_argument_binding"))
            }
            ParserError::UnresolvedWidth { .. } => Some(Box::new("unresolved_width")),
            ParserError::Scheduler(_) | ParserError::SchedulerWithLocation { .. } => {
                Some(Box::new("scheduler"))
            }
            ParserError::ExternSignatureMismatch { .. } => {
                Some(Box::new("extern_signature_mismatch"))
            }
            ParserError::ProcessRequiresSimulation(_) => {
                Some(Box::new("process_requires_simulation"))
            }
            ParserError::TopNotFound { .. } => Some(Box::new("top_not_found")),
            ParserError::GenericTop { .. } => Some(Box::new("generic_top")),
            ParserError::SirVerify { .. } => Some(Box::new("sir_verify")),
            ParserError::SltVerify { .. } | ParserError::SltConstruction(_) => {
                Some(Box::new("slt_verify"))
            }
        }
    }

    fn severity(&self) -> Option<miette::Severity> {
        Some(miette::Severity::Error)
    }

    fn source_code(&self) -> Option<&dyn miette::SourceCode> {
        let location = match self {
            ParserError::Unsupported {
                source_location, ..
            }
            | ParserError::IllegalContext {
                source_location, ..
            }
            | ParserError::Internal {
                source_location, ..
            }
            | ParserError::MissingExternalModule {
                source_location, ..
            }
            | ParserError::MemoryFile {
                source_location, ..
            }
            | ParserError::InvalidFunctionArgumentBinding {
                source_location, ..
            }
            | ParserError::UnresolvedWidth {
                source_location, ..
            } => source_location.as_ref(),
            ParserError::SchedulerWithLocation {
                source_locations, ..
            } => source_locations.first(),
            _ => None,
        };
        location.map(|location| &location.source as &dyn miette::SourceCode)
    }

    fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
        let location = match self {
            ParserError::Unsupported {
                source_location, ..
            }
            | ParserError::IllegalContext {
                source_location, ..
            }
            | ParserError::Internal {
                source_location, ..
            }
            | ParserError::MissingExternalModule {
                source_location, ..
            }
            | ParserError::MemoryFile {
                source_location, ..
            }
            | ParserError::InvalidFunctionArgumentBinding {
                source_location, ..
            }
            | ParserError::UnresolvedWidth {
                source_location, ..
            } => source_location.as_ref(),
            _ => None,
        };
        if let Some(location) = location {
            return Some(Box::new(std::iter::once(
                miette::LabeledSpan::new_with_span(
                    Some("Error location".to_string()),
                    location.span,
                ),
            )));
        }

        match self {
            ParserError::SchedulerWithLocation {
                source_locations, ..
            } => {
                let first_path = source_locations.first().and_then(SourceLocation::path)?;
                let labels = source_locations
                    .iter()
                    .filter(move |location| location.path() == Some(first_path))
                    .map(|location| {
                        miette::LabeledSpan::new_with_span(
                            Some("loop participant".to_string()),
                            location.span,
                        )
                    })
                    .collect::<Vec<_>>();
                if labels.is_empty() {
                    None
                } else {
                    Some(Box::new(labels.into_iter()))
                }
            }
            _ => None,
        }
    }
}
