//! Standalone SystemVerilog preprocessing producing token-bearing units that
//! downstream elaboration consumes without re-lexing or re-preprocessing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use celox_sv_analyzer as sv;

use crate::FrontendWarning;

pub use celox_sv_analyzer::syntax::SourceEncoding as SvSourceEncoding;

/// Configuration for SystemVerilog preprocessing (`-I`, `-D`, source encoding,
/// and compilation-unit grouping).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SvPreprocessOptions {
    include_paths: Vec<PathBuf>,
    defines: Vec<(String, Option<String>)>,
    source_encoding: SvSourceEncoding,
    single_unit: bool,
}

impl Default for SvPreprocessOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl SvPreprocessOptions {
    /// Create default options: single compilation unit (IEEE 1800-2023 3.12.1),
    /// default source encoding, no include paths or command-line defines.
    pub fn new() -> Self {
        Self {
            include_paths: Vec::new(),
            defines: Vec::new(),
            source_encoding: SvSourceEncoding::default(),
            single_unit: true,
        }
    }

    /// Append one include search directory (`-I`).
    pub fn include_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.include_paths.push(path.into());
        self
    }

    /// Append include search directories (`-I`), in order.
    pub fn include_dirs(mut self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        self.include_paths.extend(paths.into_iter().map(Into::into));
        self
    }

    /// Define a command-line macro (`-D NAME` or `-D NAME=VALUE`).
    /// When `value` is `None`, the macro expands to `1`.
    pub fn define(mut self, name: impl Into<String>, value: Option<impl Into<String>>) -> Self {
        self.defines.push((name.into(), value.map(Into::into)));
        self
    }

    /// Define a command-line macro with no explicit value (expands to `1`).
    pub fn define_flag(self, name: impl Into<String>) -> Self {
        self.define(name, None::<String>)
    }

    /// Select the encoding policy used when reading included header files.
    pub fn source_encoding(mut self, encoding: SvSourceEncoding) -> Self {
        self.source_encoding = encoding;
        self
    }

    /// Control whether all input sources share one compilation unit
    /// (`true`, the default) or each source is preprocessed independently.
    pub fn single_unit(mut self, single_unit: bool) -> Self {
        self.single_unit = single_unit;
        self
    }

    pub fn include_paths(&self) -> &[PathBuf] {
        &self.include_paths
    }

    pub fn defines(&self) -> &[(String, Option<String>)] {
        &self.defines
    }

    pub fn get_source_encoding(&self) -> SvSourceEncoding {
        self.source_encoding
    }

    pub fn is_single_unit(&self) -> bool {
        self.single_unit
    }
}

/// A source file or included header read during preprocessing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreprocessedSvFile {
    pub path: PathBuf,
    pub text: Arc<str>,
}

#[derive(Debug)]
struct PreprocessedSvInner {
    units: Vec<sv::syntax::PreprocessedUnit>,
    observed_files: Vec<PreprocessedSvFile>,
    warnings: Vec<FrontendWarning>,
}

/// Preprocessed SystemVerilog compilation units, ready to be passed directly to
/// simulation builders without a second preprocessing or lexing pass.
///
/// Cloning is O(1) via internal reference counting, making it cheap to reuse
/// across fallback builds (for example native JIT falling back to the
/// interpreter) or multiple top configurations.
#[derive(Debug, Clone)]
pub struct PreprocessedSv {
    inner: Arc<PreprocessedSvInner>,
}

impl PreprocessedSv {
    /// All source files and included headers observed during preprocessing, in
    /// order of first observation (excluding synthetic command-line macro
    /// definitions). Headers containing only unused macro definitions or no
    /// emitted tokens are included.
    pub fn observed_files(&self) -> &[PreprocessedSvFile] {
        &self.inner.observed_files
    }

    /// Non-fatal warnings emitted by the preprocessor.
    pub fn warnings(&self) -> &[FrontendWarning] {
        &self.inner.warnings
    }

    /// Number of compilation units produced (`1` when `single_unit` is true and
    /// at least one source was provided, or one per source when `single_unit`
    /// is false).
    pub fn unit_count(&self) -> usize {
        self.inner.units.len()
    }

    /// Whether no compilation units were produced (empty input source list).
    pub fn is_empty(&self) -> bool {
        self.inner.units.is_empty()
    }

    /// Render the expanded token streams back into SystemVerilog text.
    ///
    /// Prefer passing [`PreprocessedSv`] directly to simulator builders rather
    /// than rendering and reparsing this text.
    pub fn text(&self) -> String {
        let mut rendered = String::new();
        for unit in &self.inner.units {
            if self.inner.units.len() > 1 {
                rendered.push_str(&format!(
                    "\n`line 1 {:?} 0\n",
                    unit.path().to_string_lossy()
                ));
            }
            rendered.push_str(&unit.text());
            if !rendered.ends_with('\n') {
                rendered.push('\n');
            }
        }
        rendered
    }

    pub(crate) fn find_source_text(&self, path: &Path) -> Option<Arc<str>> {
        self.inner
            .observed_files
            .iter()
            .find(|file| file.path == path)
            .map(|file| file.text.clone())
    }

    pub(crate) fn parse(
        &self,
        first_modules: bool,
    ) -> Result<Vec<sv::ParsedSource>, sv::AnalyzerError> {
        sv::ParsedSource::parse_preprocessed_units(&self.inner.units, first_modules)
    }
}

/// Preprocess SystemVerilog sources into reusable token-bearing compilation
/// units with observed file provenance and warnings.
pub fn preprocess_sv_sources(
    sources: &[(&str, &Path)],
    options: &SvPreprocessOptions,
) -> Result<PreprocessedSv, sv::AnalyzerError> {
    let includes: Vec<&Path> = options.include_paths.iter().map(PathBuf::as_path).collect();
    let result = sv::syntax::preprocess_units(
        sources,
        &options.defines,
        &includes,
        options.source_encoding,
        options.single_unit,
    )?;
    let observed_files = result
        .observed_files
        .into_iter()
        .map(|file| PreprocessedSvFile {
            path: file.path,
            text: file.text,
        })
        .collect();
    let warnings = FrontendWarning::preprocessor(&result.warnings);
    Ok(PreprocessedSv {
        inner: Arc::new(PreprocessedSvInner {
            units: result.units,
            observed_files,
            warnings,
        }),
    })
}

/// Report whether `code` contains any SystemVerilog preprocessor directive or
/// macro invocation token outside comments, string literals, and escaped
/// identifiers.
pub fn sv_has_directives(code: &str, path: &Path) -> Result<bool, sv::AnalyzerError> {
    sv::syntax::has_directives(code, path)
}
