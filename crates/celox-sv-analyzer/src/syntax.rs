//! Parsing entry point and source directive inspection.
//!
//! Owned native declaration arenas are the public parse result. Unsupported
//! body classes retain explicit native boundaries for semantic diagnostics.

use std::path::Path;

use crate::AnalyzerError;
pub use celox_sv_syntax::{PreprocessWarningKind, SourceEncoding};

/// A source file or included header observed during preprocessing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedFile {
    pub path: std::path::PathBuf,
    pub text: std::sync::Arc<str>,
}

/// One preprocessed SystemVerilog compilation unit, retaining its token stream
/// and original source map so downstream parsers avoid re-lexing or
/// re-preprocessing expanded text.
#[derive(Debug, Clone)]
pub struct PreprocessedUnit {
    pub(crate) path: std::path::PathBuf,
    pub(crate) sources: celox_sv_syntax::SourceMap,
    pub(crate) tokens: Vec<celox_sv_syntax::Token>,
}

impl PreprocessedUnit {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn text(&self) -> String {
        celox_sv_syntax::Preprocessed::render_tokens(&self.tokens)
    }

    pub fn files(&self) -> &[celox_sv_syntax::SourceFile] {
        self.sources.files()
    }
}

/// Preprocessed compilation units together with all observed source and header
/// files and any preprocessor warnings.
#[derive(Debug, Clone)]
pub struct PreprocessedSources {
    pub units: Vec<PreprocessedUnit>,
    pub observed_files: Vec<ObservedFile>,
    pub warnings: Vec<SourceWarning>,
}

impl PreprocessedSources {
    pub fn text(&self) -> String {
        let mut rendered = String::new();
        for unit in &self.units {
            if self.units.len() > 1 {
                rendered.push_str(&format!("\n`line 1 {:?} 0\n", unit.path.to_string_lossy()));
            }
            rendered.push_str(&unit.text());
            if !rendered.ends_with('\n') {
                rendered.push('\n');
            }
        }
        rendered
    }
}

fn push_observed_files(
    sources: &celox_sv_syntax::SourceMap,
    skip_prefix: usize,
    seen: &mut fxhash::FxHashSet<(std::path::PathBuf, std::sync::Arc<str>)>,
    out: &mut Vec<ObservedFile>,
) {
    for file in &sources.files()[skip_prefix..] {
        if seen.insert((file.path.clone(), file.text.clone())) {
            out.push(ObservedFile {
                path: file.path.clone(),
                text: file.text.clone(),
            });
        }
    }
}

fn append_unit_tokens(all: &mut Vec<celox_sv_syntax::Token>, next: Vec<celox_sv_syntax::Token>) {
    if !all.is_empty()
        && !next.is_empty()
        && all
            .last()
            .is_some_and(|token| token.kind != celox_sv_syntax::TokenKind::Newline)
    {
        let origin = all.last().expect("non-empty token stream").origin;
        all.push(celox_sv_syntax::Token::newline(origin));
    }
    all.extend(next);
}

/// Expand ordered SystemVerilog sources into token-bearing compilation units
/// without rendering them back to text.
///
/// When `single_unit` is true, all sources share one compilation unit (IEEE
/// 1800-2023 3.12.1) and macro state persists across files. When false, each
/// source is preprocessed in its own compilation unit seeded with `macros`.
pub fn preprocess_units(
    sources: &[(&str, &Path)],
    macros: &[(String, Option<String>)],
    includes: &[&Path],
    source_encoding: SourceEncoding,
    single_unit: bool,
) -> Result<PreprocessedSources, AnalyzerError> {
    let mut observed_files = Vec::new();
    let mut seen = fxhash::FxHashSet::default();
    let mut warnings = Vec::new();
    if sources.is_empty() {
        return Ok(PreprocessedSources {
            units: Vec::new(),
            observed_files,
            warnings,
        });
    }
    if single_unit {
        let mut unit = preprocessor(macros, includes, source_encoding)?;
        let cmd_files = unit.sources.files().len();
        let mut tokens = Vec::new();
        for (code, path) in sources {
            let (file_tokens, diagnostics) = unit
                .preprocess_tokens(code, path)
                .map_err(|error| AnalyzerError::Parse(error.to_string()))?;
            append_unit_tokens(&mut tokens, file_tokens);
            warnings.extend(source_warnings(&unit, &diagnostics));
        }
        push_observed_files(&unit.sources, cmd_files, &mut seen, &mut observed_files);
        let first_path = sources[0].1.to_path_buf();
        return Ok(PreprocessedSources {
            units: vec![PreprocessedUnit {
                path: first_path,
                sources: unit.sources,
                tokens,
            }],
            observed_files,
            warnings,
        });
    }
    let mut units = Vec::with_capacity(sources.len());
    for (code, path) in sources {
        let mut unit = preprocessor(macros, includes, source_encoding)?;
        let cmd_files = unit.sources.files().len();
        let (tokens, diagnostics) = unit
            .preprocess_tokens(code, path)
            .map_err(|error| AnalyzerError::Parse(error.to_string()))?;
        warnings.extend(source_warnings(&unit, &diagnostics));
        push_observed_files(&unit.sources, cmd_files, &mut seen, &mut observed_files);
        units.push(PreprocessedUnit {
            path: (*path).to_path_buf(),
            sources: unit.sources,
            tokens,
        });
    }
    Ok(PreprocessedSources {
        units,
        observed_files,
        warnings,
    })
}

/// Report whether `code` contains any SystemVerilog preprocessor directive or
/// macro invocation token outside comments, string literals, and escaped
/// identifiers.
pub fn has_directives(code: &str, path: &Path) -> Result<bool, AnalyzerError> {
    if !code.contains('`') {
        return Ok(false);
    }
    let mut map = celox_sv_syntax::SourceMap::default();
    let file = map.add(path, code);
    let tokens = celox_sv_syntax::lex(&map, file)
        .map_err(|error| AnalyzerError::Parse(error.to_string()))?;
    Ok(tokens.iter().any(|token| token.text.starts_with('`')))
}

/// Source the preprocessor expanded, with the non-standard source it
/// accepted on the way.
#[derive(Debug, Clone)]
pub struct Expanded {
    pub text: String,
    pub warnings: Vec<SourceWarning>,
}

/// Non-standard source that the preprocessor accepted (see
/// [`celox_sv_syntax::PreprocessWarningKind`]): bytes `start..end` of file
/// `path`, whose text is `source`.
#[derive(Debug, Clone)]
pub struct SourceWarning {
    pub kind: celox_sv_syntax::PreprocessWarningKind,
    pub path: std::path::PathBuf,
    pub source: std::sync::Arc<str>,
    pub start: usize,
    pub end: usize,
}

fn source_warnings(
    preprocessor: &celox_sv_syntax::Preprocessor,
    warnings: &[celox_sv_syntax::PreprocessWarning],
) -> Vec<SourceWarning> {
    warnings
        .iter()
        .map(|warning| {
            let file = preprocessor.sources.file(warning.span.file);
            SourceWarning {
                kind: warning.kind,
                path: file.path.clone(),
                source: file.text.clone(),
                start: warning.span.start,
                end: warning.span.end,
            }
        })
        .collect()
}

/// Expand macros and includes using the native preprocessor.
/// Each call is one compilation unit; source-defined macros do not escape it.
/// Command-line macros without a value expand to `1`. Compiler directives such
/// as `timescale`, `line` and `default_nettype` remain in the returned source.
pub fn preprocess_source(
    code: &str,
    path: &Path,
    macros: &[(String, Option<String>)],
    includes: &[&Path],
) -> Result<Expanded, AnalyzerError> {
    preprocess_source_with_encoding(code, path, macros, includes, SourceEncoding::default())
}

/// Expand one compilation unit with an explicit source/header encoding policy.
pub fn preprocess_source_with_encoding(
    code: &str,
    path: &Path,
    macros: &[(String, Option<String>)],
    includes: &[&Path],
    source_encoding: SourceEncoding,
) -> Result<Expanded, AnalyzerError> {
    let mut preprocessor = preprocessor(macros, includes, source_encoding)?;
    let (text, warnings) = preprocessor.preprocess_text(code, path).map_err(|error| {
        let span = crate::source_tree::syntax_error_span(&error);
        AnalyzerError::Parse(error.to_string()).with_location(Some(span))
    })?;
    Ok(Expanded {
        text,
        warnings: source_warnings(&preprocessor, &warnings),
    })
}

/// Expand ordered source files as one compilation unit (IEEE 1800-2023 3.12.1).
/// Macros, including definitions and undefinitions in headers, survive between
/// files. Each call starts a fresh unit with the supplied command-line macros.
/// The returned text retains file boundaries through `line directives.
pub fn preprocess_sources(
    sources: &[(&str, &Path)],
    macros: &[(String, Option<String>)],
    includes: &[&Path],
) -> Result<Expanded, AnalyzerError> {
    preprocess_sources_with_encoding(sources, macros, includes, SourceEncoding::default())
}

/// Expand ordered compilation-unit sources with an explicit header encoding policy.
pub fn preprocess_sources_with_encoding(
    sources: &[(&str, &Path)],
    macros: &[(String, Option<String>)],
    includes: &[&Path],
    source_encoding: SourceEncoding,
) -> Result<Expanded, AnalyzerError> {
    let mut preprocessor = preprocessor(macros, includes, source_encoding)?;
    let mut expanded = String::new();
    let mut warnings = Vec::new();
    for (code, path) in sources {
        let (text, diagnostics) = preprocessor.preprocess_text(code, path).map_err(|error| {
            let span = crate::source_tree::syntax_error_span(&error);
            AnalyzerError::Parse(error.to_string()).with_location(Some(span))
        })?;
        // A newline also separates files ending in a line comment or token.
        expanded.push_str(&format!("\n`line 1 {:?} 0\n", path.to_string_lossy()));
        expanded.push_str(&text);
        expanded.push('\n');
        warnings.extend(source_warnings(&preprocessor, &diagnostics));
    }
    Ok(Expanded {
        text: expanded,
        warnings,
    })
}

/// Expand a compilation unit for a consumer that must edit SV text before
/// parsing it again. Restore the source positions of calls in includes,
/// at macro invocations, and when returning to the surrounding file.
pub fn preprocess_for_rewrite(
    sources: &[(&str, &Path)],
    macros: &[(String, Option<String>)],
    includes: &[&Path],
    source_encoding: SourceEncoding,
) -> Result<Expanded, AnalyzerError> {
    use celox_sv_syntax::Preprocessed;
    use std::fmt::Write as _;
    let mut pp = preprocessor(macros, includes, source_encoding)?;
    let mut text = String::new();
    let mut warnings = Vec::new();
    for (code, path) in sources {
        let (tokens, diagnostics) = pp.preprocess_tokens(code, path).map_err(|error| {
            let span = crate::source_tree::syntax_error_span(&error);
            AnalyzerError::Parse(error.to_string()).with_location(Some(span))
        })?;
        warnings.extend(source_warnings(&pp, &diagnostics));
        let mut start = 0;
        let mut expected = None;
        for (i, token) in tokens.iter().enumerate() {
            if !token.is_trivia() {
                let span = pp.sources.invocation(token.origin);
                let physical = pp.sources.file(span.file).line_column(span.start).0;
                if expected != Some((span.file, physical)) {
                    // Keep normal spelling and separators within each
                    // contiguous run, including retained directives.
                    text.push_str(&Preprocessed::render_tokens(&tokens[start..i]));
                    let (file, line, _) = pp.sources.logical_location(span);
                    writeln!(text, "\n`line {line} {:?} 0", file.to_string_lossy()).unwrap();
                    start = i;
                    expected = Some((span.file, physical));
                }
            }
            if let Some((_, next)) = &mut expected {
                *next += token.text.matches('\n').count();
            }
        }
        text.push_str(&Preprocessed::render_tokens(&tokens[start..]));
        text.push('\n');
    }
    Ok(Expanded { text, warnings })
}

fn preprocessor(
    macros: &[(String, Option<String>)],
    includes: &[&Path],
    source_encoding: SourceEncoding,
) -> Result<celox_sv_syntax::Preprocessor, AnalyzerError> {
    let mut preprocessor = celox_sv_syntax::Preprocessor::new(celox_sv_syntax::Options {
        include_paths: includes.iter().map(|path| path.to_path_buf()).collect(),
        ..Default::default()
    })
    .with_source_encoding(source_encoding);
    for (name, value) in macros {
        let definition = format!("`define {name} {}\n", value.as_deref().unwrap_or("1"));
        preprocessor
            .preprocess(&definition, Path::new("<command-line>"))
            .map_err(|error| AnalyzerError::Parse(error.to_string()))?;
    }
    Ok(preprocessor)
}

/// Parse native source syntax with authored tokens and original source origins.
///
/// The native parser validates supported syntax and structural boundaries.
/// Syntax classes that remain unsupported are retained explicitly; semantic
/// analysis reports their unsupported behavior.
///
/// ```
/// use std::path::Path;
/// let syntax: celox_sv_syntax::Declarations =
///     celox_sv_analyzer::syntax::parse_source("module M; endmodule", Path::new("m.sv"))?;
/// assert_eq!(syntax.units[0].name.spelling, "M");
/// # Ok::<(), celox_sv_analyzer::AnalyzerError>(())
/// ```
///
/// Syntax arenas do not expose an implicit source-tree iterator:
///
/// ```compile_fail
/// let syntax = celox_sv_analyzer::syntax::parse_source(
///     "module M; endmodule", std::path::Path::new("m.sv")).unwrap();
/// syntax.into_iter();
/// ```
pub fn parse_source(
    code: &str,
    path: &Path,
) -> Result<celox_sv_syntax::Declarations, AnalyzerError> {
    Ok(crate::source_tree::parse_source(code, path)?.into_declarations())
}

/// Check the grammar of a compilation unit before binding names, applying
/// bind directives or expanding let declarations and checker instances.
pub fn check_syntax(code: &str, path: &Path) -> Result<(), AnalyzerError> {
    celox_sv_syntax::Declarations::parse_syntax(code, path).map_err(crate::source_tree::parse_error)
}

/// Parse compilation units of one design including cross-file bind targets,
/// without elaborating module interfaces or package bodies.
pub fn parse_units(
    sources: &[(&str, &Path)],
) -> Result<Vec<celox_sv_syntax::Declarations>, AnalyzerError> {
    Ok(crate::source_tree::parse_units(sources, false)?
        .into_iter()
        .map(|(tree, _)| tree.into_declarations())
        .collect())
}

pub fn source_module_implicit_net_permissions(
    code: &str,
    path: &Path,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    implicit_net_permissions(code, path, None)
}

/// [`source_module_implicit_net_permissions`] of the modules a source
/// declares first, as [`crate::ParsedSource::parse_with_first_modules`]
/// keeps them: `declared` holds the modules of the sources before this one
/// and receives those of this one. The body of a later declaration is left
/// out, its directives too.
pub fn source_first_module_implicit_net_permissions(
    code: &str,
    path: &Path,
    declared: &mut fxhash::FxHashSet<String>,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    implicit_net_permissions(code, path, Some(declared))
}

fn implicit_net_permissions(
    code: &str,
    path: &Path,
    declared: Option<&mut fxhash::FxHashSet<String>>,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    let mut preprocessor = celox_sv_syntax::Preprocessor::new(celox_sv_syntax::Options {
        includes: celox_sv_syntax::IncludePolicy::Ignore,
        strip_comments: true,
        ..Default::default()
    });
    let source = preprocessor.parser_tokens(code, path).map_err(|error| {
        let span = crate::source_tree::syntax_error_span(&error);
        AnalyzerError::Parse(error.to_string()).with_location(Some(span))
    })?;
    net_permissions(
        celox_sv_syntax::TokenSlice::new(&source),
        declared,
        |_, name| name.to_owned(),
    )
}

pub(crate) fn net_permissions(
    source: celox_sv_syntax::TokenSlice<'_>,
    mut declared: Option<&mut fxhash::FxHashSet<String>>,
    module_key: impl Fn(usize, &str) -> String,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    // Look ahead only at module headers. The iterator borrows the original
    // tokens, so scanning directives needs no second token table.
    let mut tokens = source
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.is_trivia())
        .map(|(at, t)| (at, t.text));
    let mut modules = Vec::new();
    // The syntax tree supplies the actual kind to implicit declarations
    // (6.10, 22.8). Track the spelling to detect changes even between
    // two kinds that both permit implicit nets.
    let mut net_type = "wire";
    let mut current_module = None;
    let mut previous = None;
    while let Some((at, token)) = tokens.next() {
        let last = previous.replace(token);
        match token {
            "default_nettype" if last == Some("`") => {
                if let Some((_, value)) = tokens.next() {
                    if !matches!(
                        value,
                        "wire"
                            | "tri"
                            | "tri0"
                            | "tri1"
                            | "wand"
                            | "triand"
                            | "wor"
                            | "trior"
                            | "trireg"
                            | "uwire"
                            | "none"
                    ) {
                        return Err(AnalyzerError::Parse(format!(
                            "invalid `default_nettype {value}"
                        )));
                    }
                    if value != net_type
                        && let Some(module) = current_module
                    {
                        return Err(AnalyzerError::Unsupported(format!(
                            "`default_nettype change inside module `{module}`"
                        )));
                    }
                    net_type = value;
                }
            }
            "resetall" if last == Some("`") => {
                if net_type != "wire"
                    && let Some(module) = current_module
                {
                    return Err(AnalyzerError::Unsupported(format!(
                        "`default_nettype change inside module `{module}`"
                    )));
                }
                net_type = "wire";
            }
            "module" | "macromodule" => {
                let mut header = tokens.clone();
                let Some((_, first)) = header.next() else {
                    continue;
                };
                let name = if matches!(first, "automatic" | "static") {
                    let Some((_, name)) = header.next() else {
                        continue;
                    };
                    name
                } else {
                    first
                };
                if last != Some("extern")
                    && let Some(declared) = declared.as_deref_mut()
                    && !declared.insert(crate::ast::instances::normalize_identifier(name))
                {
                    // A later declaration: skip to its `endmodule`, past
                    // nested module declarations.
                    let mut depth = 1usize;
                    for (_, nested) in tokens.by_ref() {
                        match nested {
                            "module" | "macromodule" => depth += 1,
                            "endmodule" => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    modules.push((module_key(at, name), net_type != "none"));
                    current_module = Some(name);
                }
            }
            "endmodule" => current_module = None,
            _ => {}
        }
    }
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewritten_units_keep_macro_call_sites_and_file_boundaries() {
        let sources = [
            (
                "`define CALL entry()\nmodule M; initial begin",
                Path::new("first.sv"),
            ),
            (
                "\n`CALL;\n`line 40 \"remapped.svh\" 0\n`CALL; end endmodule",
                Path::new("second.sv"),
            ),
        ];
        let expanded =
            preprocess_for_rewrite(&sources, &[], &[], SourceEncoding::default()).unwrap();
        let tree = crate::source_tree::parse_source(&expanded.text, sources[0].1).unwrap();
        let syntax = tree.declarations();
        let locations: Vec<_> = syntax
            .tokens
            .iter()
            .filter(|token| token.text == "entry")
            .map(|token| {
                let (file, line, _) = syntax.sources.logical_location(token.origin.spelling);
                (file, line)
            })
            .collect();
        assert_eq!(
            locations,
            [(Path::new("second.sv"), 2), (Path::new("remapped.svh"), 40)]
        );
    }

    #[test]
    fn net_permissions_look_past_lifetimes_and_skip_nested_duplicates() {
        let code = "`default_nettype none
            module /*a*/ automatic A; endmodule
            module static A;
                module Inner; endmodule
                `default_nettype wire
            endmodule
            macromodule /*b*/ static B; endmodule
            `resetall
            module C; endmodule";
        let mut names = fxhash::FxHashSet::default();
        let permissions =
            source_first_module_implicit_net_permissions(code, Path::new("names.sv"), &mut names)
                .unwrap();
        assert_eq!(
            permissions,
            [("A".into(), false), ("B".into(), false), ("C".into(), true)]
        );
        assert_eq!(names.len(), 3);
        assert!(!names.contains("Inner"));
        let later = source_first_module_implicit_net_permissions(
            "extern module A(); module A; endmodule module automatic D; endmodule",
            Path::new("later.sv"),
            &mut names,
        )
        .unwrap();
        assert_eq!(later, [("A".into(), true), ("D".into(), true)]);
        assert_eq!(names.len(), 4);
    }
    #[test]
    fn anonymous_enum_declarations_materialize_storage() {
        for items in ["a,b,c", "start=10,step[10]", "start=10,stop[11:13]"] {
            let code = format!("module M; enum {{{items}}} e; endmodule");
            let ir = crate::analyze_source(&code, Path::new("anonymous-enum.sv")).unwrap();
            assert_eq!(
                ir.modules()[0]
                    .signals()
                    .iter()
                    .map(|signal| signal.name())
                    .collect::<Vec<_>>(),
                ["e"]
            );
        }
    }

    #[test]
    fn specify_timing_items_retain_their_unsupported_diagnostic() {
        for timing in [
            "$setuphold(posedge clk, a, D, D,,a);",
            "$recrem(posedge clk, a, D, D,,,,clk);",
            "$timeskew(posedge clk, a, D);",
        ] {
            let code = format!(
                "module M(input a, clk, output y); assign y=a; specify specparam D=1; {timing} endspecify endmodule"
            );
            let path = Path::new("timing.sv");
            parse_source(&code, path).unwrap();
            let err = crate::analyze_source(&code, path).unwrap_err();
            assert!(
                matches!(&err, AnalyzerError::Unsupported(reason) if reason.contains("specify block")),
                "{err}"
            );
        }
    }

    #[test]
    fn timing_checks_require_constant_nonnegative_limits_and_variable_notifiers() {
        let path = Path::new("setup.sv");
        for args in [
            "a, clk, -1",
            "a, clk, a",
            "a, clk, 1, net",
            "a, clk, 0, missing",
        ] {
            for name in ["$setup", "$hold", "$recovery", "$removal", "$skew"] {
                let code = format!(
                    "module M(input a, clk); wire net; specify {name}({args}); endspecify endmodule"
                );
                crate::analyze_source(&code, path).unwrap_err();
            }
        }
        for args in ["-1", "a", "1, net", "0, missing"] {
            let code = format!(
                "module M(input a, clk); wire net; specify $period(posedge clk, {args}); endspecify endmodule"
            );
            crate::analyze_source(&code, path).unwrap_err();
        }
        for args in ["-1", "2, -1", "2, a", "0, 0, missing", "1, 0, net"] {
            let code = format!(
                "module M(input a, clk); wire net; specify $width(posedge clk, {args}); endspecify endmodule"
            );
            crate::analyze_source(&code, path).unwrap_err();
        }
    }

    #[test]
    fn private_specparam_concatenations_require_integral_operands_in_all_arms() {
        let path = Path::new("timing-concat.sv");
        for value in [
            "1:2:{3.0}",
            "{2{R}}:2:3",
            "{R+1.0}",
            "1:({R}:2:3):4",
            "{real'(3)}",
        ] {
            let code = format!(
                "module M; specify specparam R=1.5; specparam D={value}; endspecify endmodule"
            );
            let err = crate::analyze_source(&code, path).unwrap_err();
            assert!(
                matches!(&err, AnalyzerError::IllegalOperand { operator, operand: "real" } if operator == "{}"),
                "{code}: {err}"
            );
        }
        crate::analyze_source(
            "module M; specify specparam R=1.5; specparam D={2{$rtoi(R)}}; endspecify endmodule",
            path,
        )
        .unwrap();
    }

    #[test]
    fn specparam_array_pattern_keys_are_value_references() {
        let path = Path::new("timing-pattern.sv");
        crate::analyze_source(
            "module M; if (1) begin : g localparam D=0; int a[2]; initial a='{D:9,default:0}; end \
             specparam D=1; int b[2]; initial b='{D:4,default:0}; endmodule",
            path,
        )
        .unwrap();
        crate::analyze_source(
            "module M; typedef struct packed {int D;} S; specify specparam V=S'{D:2}; specparam D=7; endspecify endmodule", path,
        ).unwrap();
        // An index key in the same position is still a value read.
        assert!(crate::analyze_source(
            "module M; specparam D=0; typedef logic [1:0] A; specify specparam V=A'{D:1'b1, default:1'b0}; specparam D=1; endspecify endmodule",
            path,
        ).is_err());
        for (statements, reason) in [
            (
                "int a[2]; initial a='{D:4,default:0}; specparam D=1;",
                "referenced before its declaration",
            ),
            (
                "int a[int]; initial a='{D:4}; specparam D=1;",
                "referenced before its declaration",
            ),
            (
                "specparam D=1; localparam int A[2]='{D:4,default:0};",
                "used in a value parameter initializer",
            ),
        ] {
            let code = format!("module M; {statements} endmodule");
            let err = crate::analyze_source(&code, path).unwrap_err();
            assert!(
                matches!(err.source_error(), AnalyzerError::InvalidSpecparamUse { name, reason: actual } if name == "D" && *actual == reason),
                "{code}: {err}"
            );
        }
    }

    #[test]
    fn pulse_limits_validate_values_terminals_and_supported_delays() {
        let analyze = |items: &str| {
            let code = format!(
                "module M(input wire a,b, output wire y); assign y = a; specify {items} endspecify endmodule"
            );
            crate::analyze_source(&code, Path::new("pulse.sv")).unwrap_err()
        };
        for limit in ["-1", "a", "1'bx"] {
            analyze(&format!("specparam PATHPULSE$=({limit}); (a=>y)=5;"));
            analyze(&format!("specparam PATHPULSE$=(0,{limit}); (a=>y)=5;"));
        }
        for (items, expected) in [
            ("specparam PATHPULSE$=(2,1); (a=>y)=5;", "error limit"),
            (
                "specparam PATHPULSE$=(1,E), E=3; (a=>y)=5;",
                "referenced before its declaration",
            ),
            ("(a=>y)=5; pulsestyle_onevent y;", "must precede"),
            ("(a=>y)=5; showcancelled y;", "must precede"),
            ("(a=>y)=5; noshowcancelled y;", "must precede"),
            (
                "pulsestyle_ondetect y; specparam PATHPULSE$=(1,4); (a=>y)=5;",
                "pulsestyle_ondetect",
            ),
        ] {
            let err = analyze(items);
            assert!(err.to_string().contains(expected), "{items}: {err}");
        }
        for name in ["a", "missing"] {
            assert!(matches!(
                analyze(&format!("pulsestyle_onevent {name}; (a=>y)=5;")),
                AnalyzerError::InvalidModulePathTerminal { .. }
            ));
        }
        for name in ["PATHPULSE$a$missing", "PATHPULSE$y$a", "PATHPULSE$a$b"] {
            assert!(matches!(
                analyze(&format!("specparam {name}=(1); (a=>y)=5;")),
                AnalyzerError::InvalidModulePathTerminal { .. }
            ));
        }
        for items in [
            "specparam PATHPULSE$=(1,6); (a=>y)=5;",
            "specparam PATHPULSE$=(1); (a=>y)=(5,6);",
            "specparam PATHPULSE$=(6); (a=>y)=5;",
            "specparam PATHPULSE$a$y=(1); (a=>y)=5; (b=>y)=5;",
        ] {
            let err = analyze(items);
            assert!(
                matches!(&err, AnalyzerError::Unsupported(s) if s.contains("PATHPULSE$")),
                "{items}: {err}"
            );
        }
    }

    #[test]
    fn module_paths_reject_drivers_requiring_additional_timing_rules() {
        for (driver, paths, reason) in [
            (
                "assign y=a;",
                "if (a+b) (a=>y)=2;",
                "conditional module path guard",
            ),
            (
                "assign y=a;",
                "if ({a{b}}) (a=>y)=2;",
                "conditional module path guard",
            ),
            (
                "assign y=a;",
                "specparam D=2.5; if (D) (a=>y)=2;",
                "conditional module path guard",
            ),
            ("assign #1 y=a;", "(a=>y)=2;", "distributed driver delay"),
        ] {
            let code = format!(
                "module M(input wire a,b,en, output wire y); {driver} specify {paths} endspecify endmodule"
            );
            let err = crate::analyze_source(&code, Path::new("paths.sv")).unwrap_err();
            assert!(
                matches!(&err, AnalyzerError::Unsupported(text) if text.contains(reason)),
                "{err}"
            );
        }
    }

    #[test]
    fn full_module_paths_validate_every_terminal_and_merge_overlapping_lists() {
        let analyze = |paths| {
            let source = format!(
                "module M(input wire a,b,en, output wire y,z);
                   assign y=a^b; assign z=a|b;
                   specify {paths} endspecify
                 endmodule"
            );
            crate::analyze_source(&source, Path::new("full-paths.sv"))
        };
        analyze("if (en) (a,b *> y,z)=2; ifnone (a *> y,z)=3; ifnone (b *> y,z)=3;").unwrap();
        for paths in ["(a,missing *> y)=2;", "(a,b *> y,missing)=2;"] {
            let err = analyze(paths).unwrap_err();
            assert!(
                matches!(err.source_error(), AnalyzerError::InvalidModulePathTerminal { name, .. } if name == "missing"),
                "{paths}: {err}"
            );
        }
        analyze("(a,b *> y,z)=2; (b=>z)=3;").unwrap();
        analyze("(a,b *> y,z)=2; (b=>z)=1;").unwrap();
        analyze("if (b) (a=>y)=2; (b=>y)=2;").unwrap();
    }

    #[test]
    fn undriven_module_path_outputs_still_validate_terminals_and_delays() {
        let check = |items, paths| {
            let source = format!(
                "module M(input wire a, output wire y); {items} specify {paths} endspecify endmodule"
            );
            crate::analyze_source(&source, Path::new("undriven.sv"))
        };
        check(
            "",
            "(a=>y)=1; (a- => y)=(1,2); (a+=>y)=(1.1,2,3,4,5.5,6.6);",
        )
        .unwrap();
        assert!(check("", "(a=>missing)=2;").is_err());
        assert!(check("", "(a=>y)=a;").is_err());
        assert!(check("C c(.out(y));", "(a=>y)=2;").is_err());
        assert!(check("initial force y=0;", "(a=>y)=2;").is_err());
    }

    #[test]
    fn conditional_module_paths_allow_distinct_choices_per_source() {
        for paths in [
            "(a=>y)=2;",
            "if (en) (a=>y)=2; if (en) (en=>y)=2;",
            "if (en) (a=>y)=2; if (~en) (b=>y)=2;",
            "if (en) (a=>y)=(2,3); if (en) (b=>y)=(2,4);",
            "if (en) (a=>y)=2; if (en) (b=>y)=2; if (~en) (b=>y)=4;",
            "if (en) (a=>y)=2; if (en) (b=>y)=2; ifnone (a=>y)=1; (b=>y)=1;",
            "if (en) (a=>y)=2; if (en) (b=>y)=2; ifnone (a=>y)=3; ifnone (b=>y)=4;",
        ] {
            let code = format!(
                "module M(input wire a,b,en, output wire y); assign y=a^b;
                 specify {paths} endspecify endmodule"
            );
            crate::analyze_source(&code, Path::new("paths.sv")).unwrap();
        }
    }

    #[test]
    fn module_path_guards_require_local_signal_declarations_of_integral_type() {
        for declaration in ["import pkg::*;", "real mode;", "logic mode [2];"] {
            let source = format!(
                "package pkg; bit mode; endpackage
                 module M(input wire a, output wire y);
                   {declaration} assign y=a;
                   specify if (mode) (a=>y)=2; endspecify
                 endmodule"
            );
            let error = crate::analyze_source(&source, Path::new("guard.sv")).unwrap_err();
            assert!(
                matches!(&error, AnalyzerError::Unsupported(message) if message.contains("conditional module path guard")),
                "{declaration}: {error}"
            );
        }
    }

    #[test]
    fn module_path_guards_respect_specparam_scope_and_declaration_order() {
        let escaped = r"module M(input wire a, output wire y);
            assign y=a;
            specify
              specparam [129:0] \guard.mask = 130'bx1;
              if (\guard.mask [0]) (a=>y)=2;
            endspecify
        endmodule";
        crate::analyze_source(escaped, Path::new("guard.sv")).unwrap();
        for body in [
            "specify if (D) (a=>y)=1; endspecify specparam D=1;",
            "specparam D=1; specify if (D) (a=>y)=1; specparam D=0; endspecify",
        ] {
            let source =
                format!("module M(input wire a, output wire y); assign y=a; {body} endmodule");
            let error = crate::analyze_source(&source, Path::new("guard.sv")).unwrap_err();
            assert!(
                matches!(&error, AnalyzerError::InvalidSpecparamUse { name, reason }
                if name == "D" && *reason == "referenced before its declaration"),
                "{error}"
            );
        }
    }

    #[test]
    fn specparams_cannot_initialize_value_parameters() {
        let path = Path::new("specparams.sv");
        let code = "module M; specparam delay=50; endmodule";
        parse_source(code, path).unwrap();
        crate::analyze_source(code, path).unwrap();
        for code in [
            "module M; specparam delay=50; parameter p=delay+2; endmodule",
            r"module M; specparam \delay =50; parameter p=\delay +2; endmodule",
        ] {
            let error = crate::analyze_source(code, path).unwrap_err();
            assert!(
                matches!(error, AnalyzerError::InvalidSpecparamUse { ref name, reason: "used in a value parameter initializer" } if name == "delay"),
                "{error}"
            );
        }
    }

    #[test]
    /// A deferred assertion as a module item is the same assertion in an
    /// `always_comb` (IEEE 1800-2023 16.4.3), labeled or not.
    fn module_deferred_assertions_are_always_comb_processes() {
        for keyword in ["assert", "assume", "cover"] {
            for deferral in ["#0", "final"] {
                for label in ["", "a1: "] {
                    let code = format!(
                        "module M; logic a=1; {label}{keyword} {deferral} (a!=0); endmodule"
                    );
                    let path = Path::new("module-deferred.sv");
                    parse_source(&code, path).unwrap();
                    crate::analyze_source(&code, path).unwrap();
                }
            }
        }
    }

    #[test]
    fn public_preprocessing_and_parsing_reject_nameless_pragmas() {
        let code = "`pragma\nmodule M; endmodule";
        let path = Path::new("pragma.sv");
        assert!(preprocess_source(code, path, &[], &[]).is_err());
        assert!(parse_source(code, path).is_err());
        assert!(crate::ParsedSource::parse(code, path).is_err());
    }

    #[test]
    fn command_macros_have_values_without_leaking_source_definitions() {
        let path = Path::new("macros.sv");
        let macros = [("WIDTH".into(), Some("7".into())), ("FLAG".into(), None)];
        let expanded = preprocess_source(
            "`define LOCAL 1\nmodule M; localparam N=`WIDTH+`FLAG; endmodule",
            path,
            &macros,
            &[],
        )
        .unwrap()
        .text;
        assert!(
            expanded
                .split_whitespace()
                .collect::<String>()
                .contains("N=7+1"),
            "{expanded}"
        );
        let separate = preprocess_source(
            "`ifdef LOCAL\nmodule Leaked; endmodule\n`else\nmodule Separate; endmodule\n`endif\n",
            path,
            &macros,
            &[],
        )
        .unwrap()
        .text;
        assert!(separate.contains("module Separate"), "{separate}");
        assert!(!separate.contains("module Leaked"), "{separate}");
    }

    #[test]
    fn public_native_parse_rejects_empty_gate_terminals() {
        let code = "module M; and g(a,,a); endmodule";
        let path = Path::new("invalid_body.sv");
        assert!(celox_sv_syntax::Declarations::parse(code, path).is_err());
        assert!(parse_source(code, path).is_err());
        assert!(crate::ParsedSource::parse(code, path).is_err());

        let syntax: celox_sv_syntax::Declarations =
            parse_source("module M; endmodule", Path::new("original.sv")).unwrap();
        assert_eq!(syntax.units[0].name.spelling, "M");
    }

    #[test]
    fn parsed_net_permissions_follow_expansion_reset_and_first_declarations() {
        let first = Path::new("first.sv");
        let second = Path::new("second.sv");
        let code = "\
`define DISABLE `default_nettype none
module A; endmodule
`DISABLE
module B; endmodule
`resetall
module C; endmodule";
        let shadowed = "\
module B;
`default_nettype none
endmodule
module D; endmodule";
        let units =
            crate::ParsedSource::parse_units(&[(code, first), (shadowed, second)], true).unwrap();
        assert_eq!(
            units[0].implicit_net_permissions().unwrap(),
            vec![
                ("A".to_owned(), true),
                ("B".to_owned(), false),
                ("C".to_owned(), true)
            ]
        );
        assert!(units[1].implicit_net_permissions().unwrap().is_empty());
    }

    #[test]
    fn nested_net_permissions_follow_the_declaration_key() {
        let code = "module A; module Child; int x; endmodule Child a(); endmodule
            `default_nettype none
            module B; module automatic Child; int y; endmodule Child b(); endmodule";
        let parsed = crate::ParsedSource::parse(code, Path::new("children.sv")).unwrap();
        let permissions = parsed.implicit_net_permissions().unwrap();
        let children = parsed.component_references();
        assert_eq!(children.len(), 2);
        assert_eq!(permissions.len(), 4);
        for (index, allowed) in [(1, true), (3, false)] {
            assert!(children.contains(&permissions[index].0));
            assert_eq!(permissions[index].1, allowed);
        }
        assert_ne!(permissions[1].0, permissions[3].0);
    }

    #[test]
    fn parsed_net_permissions_reject_mid_module_changes() {
        let parsed = crate::ParsedSource::parse(
            "module M;\n`default_nettype none\nendmodule",
            Path::new("inside.sv"),
        )
        .unwrap();
        assert!(
            matches!(parsed.implicit_net_permissions(),Err(AnalyzerError::Unsupported(message)) if message.contains("change inside module"))
        );
    }

    #[test]
    fn uninvoked_macro_bodies_cannot_create_modules_or_change_nettype() {
        let code = "`define PHANTOM module Hidden; endmodule\n`define DISABLE `default_nettype none\nmodule Actual; endmodule";
        assert_eq!(
            source_module_implicit_net_permissions(code, Path::new("original.sv")).unwrap(),
            [("Actual".to_owned(), true)]
        );
        let code = "`define DISABLE `default_nettype none\n`DISABLE\nmodule Actual; endmodule";
        assert_eq!(
            source_module_implicit_net_permissions(code, Path::new("original.sv")).unwrap(),
            [("Actual".to_owned(), false)]
        );
        let code =
            "`define HEADER(name) module name; endmodule\n`define ALIAS `HEADER\n`ALIAS(Actual)";
        assert_eq!(
            source_module_implicit_net_permissions(code, Path::new("original.sv")).unwrap(),
            [("Actual".to_owned(), true)]
        );
    }
}
