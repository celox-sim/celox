//! Shared source syntax and explicit semantic scope projections.

use std::path::Path;

use crate::AnalyzerError;
mod scopes;
pub(crate) use scopes::{ScopeHandle, qualify_nested, unit_items};
mod binds;
pub(crate) use binds::visible_nested_unit;
mod spans;
pub(crate) use spans::{CovergroupInteriors, Ranges, SourceText, Spans, Starts};

/// A file's native arenas, shared by the trees that view them, with the
/// index of their spans and the facts analyses derive from them, which are
/// built with the arenas (see [`Spans`]).
#[derive(Clone, Debug)]
pub(super) struct Arena {
    declarations: std::sync::Arc<celox_sv_syntax::Declarations>,
    spans: std::sync::Arc<Spans>,
    /// Tests change the arenas in place (see the `DerefMut` below); the
    /// index of the changed arenas is built when it is first read.
    #[cfg(test)]
    changed: Option<std::sync::Arc<std::sync::OnceLock<Spans>>>,
}
impl From<celox_sv_syntax::Declarations> for Arena {
    fn from(declarations: celox_sv_syntax::Declarations) -> Self {
        let spans = std::sync::Arc::new(Spans::new(&declarations));
        Self {
            declarations: std::sync::Arc::new(declarations),
            spans,
            #[cfg(test)]
            changed: None,
        }
    }
}
impl Arena {
    fn spans(&self) -> &Spans {
        #[cfg(test)]
        if let Some(changed) = &self.changed {
            return changed.get_or_init(|| Spans::new(&self.declarations));
        }
        &self.spans
    }
}
/// Tests change the arenas of a tree in place, to check what an analysis
/// makes of arenas a parse would not produce.
#[cfg(test)]
impl std::ops::DerefMut for Arena {
    fn deref_mut(&mut self) -> &mut celox_sv_syntax::Declarations {
        self.changed = Some(Default::default());
        std::sync::Arc::make_mut(&mut self.declarations)
    }
}
impl std::ops::Deref for Arena {
    type Target = celox_sv_syntax::Declarations;
    fn deref(&self) -> &celox_sv_syntax::Declarations {
        &self.declarations
    }
}

/// The arenas of a tree, being changed: the index and facts of the changed
/// arenas are built again once the change is complete.
pub(crate) struct ArenaMut<'a>(&'a mut Arena);
impl std::ops::Deref for ArenaMut<'_> {
    type Target = celox_sv_syntax::Declarations;
    fn deref(&self) -> &celox_sv_syntax::Declarations {
        &self.0.declarations
    }
}
impl std::ops::DerefMut for ArenaMut<'_> {
    fn deref_mut(&mut self) -> &mut celox_sv_syntax::Declarations {
        std::sync::Arc::make_mut(&mut self.0.declarations)
    }
}
impl Drop for ArenaMut<'_> {
    fn drop(&mut self) {
        self.0.spans = std::sync::Arc::new(Spans::new(&self.0.declarations));
        #[cfg(test)]
        {
            self.0.changed = None;
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct SourceTree {
    nested: std::sync::Arc<scopes::NestedModules>,
    declarations: Arena,
    scope: scopes::View,
    compilation_path: std::sync::Arc<std::path::PathBuf>,
    /// Module parameters captured by let calls whose caller hides their name.
    pub(crate) let_parameters: std::sync::Arc<fxhash::FxHashSet<celox_sv_syntax::ParameterId>>,
}

impl SourceTree {
    /// The tree of an empty source, for evaluation outside any scope.
    pub(crate) fn empty() -> Self {
        parse_source("", Path::new("")).expect("an empty source parses")
    }

    pub(crate) fn compilation_path(&self) -> &Path {
        &self.compilation_path
    }
    pub(crate) fn scope_handle(&self) -> ScopeHandle {
        self.scope.handle
    }
    pub(crate) fn compilation_scope(&self) -> Self {
        Self {
            scope: scopes::View::default(),
            ..self.clone()
        }
    }
    pub(crate) fn root_scopes(&self) -> Result<Vec<ScopeHandle>, AnalyzerError> {
        scopes::handles(self.declarations())
    }
    pub(crate) fn scoped(&self, handle: ScopeHandle) -> Result<Self, AnalyzerError> {
        if handle == ScopeHandle::Compilation {
            return Ok(self.compilation_scope());
        }
        if handle.unit(self.declarations()).is_none() {
            return Err(AnalyzerError::Parse(
                "explicit native unit scope is required".into(),
            ));
        }
        Ok(Self {
            scope: scopes::View {
                handle,
                selected: None,
                ports: None,
            },
            ..self.clone()
        })
    }
    pub(crate) fn with_body_membership(
        &self,
        ids: Vec<celox_sv_syntax::BodyItemId>,
    ) -> Result<Self, AnalyzerError> {
        let scope = scopes::View {
            selected: Some(ids),
            ..self.scope.clone()
        };
        scope.ids(&self.declarations)?;
        Ok(Self {
            scope,
            ..self.clone()
        })
    }
    pub(crate) fn header_port_ids(&self) -> Result<Vec<usize>, AnalyzerError> {
        let unit = self.root_unit()?;
        let ids = self
            .scope
            .ports
            .clone()
            .unwrap_or_else(|| (0..unit.ports.len()).collect());
        let mut seen = fxhash::FxHashSet::default();
        if ids
            .iter()
            .any(|id| *id >= unit.ports.len() || !seen.insert(*id))
        {
            return Err(AnalyzerError::Parse(
                "native selected header membership is invalid".into(),
            ));
        }
        Ok(ids)
    }
    pub(crate) fn with_header_membership(&self, ids: Vec<usize>) -> Result<Self, AnalyzerError> {
        let view = Self {
            scope: scopes::View {
                ports: Some(ids),
                ..self.scope.clone()
            },
            ..self.clone()
        };
        view.header_port_ids()?;
        Ok(view)
    }
    pub(crate) fn body_membership(
        &self,
    ) -> Result<Vec<celox_sv_syntax::BodyItemId>, AnalyzerError> {
        self.scope.ids(self.declarations())
    }
    pub(crate) fn root_unit(&self) -> Result<&celox_sv_syntax::Unit, AnalyzerError> {
        self.scope
            .handle
            .unit(&self.declarations)
            .ok_or_else(|| AnalyzerError::Parse("explicit native unit scope is required".into()))
    }
    pub(crate) fn root_name(&self) -> Result<String, AnalyzerError> {
        Ok(crate::ast::normalize_identifier(
            &self.root_unit()?.name.spelling,
        ))
    }
    pub(crate) fn scope_start(&self) -> Result<usize, AnalyzerError> {
        Ok(self
            .scope
            .handle
            .unit(&self.declarations)
            .map_or(0, |unit| unit.tokens.start))
    }
    pub(crate) fn declarations(&self) -> &celox_sv_syntax::Declarations {
        &self.declarations
    }
    /// The arena, to rewrite, which drops its span index.
    /// The arenas, to change them: their index and facts are built again
    /// when the change is complete.
    pub(crate) fn declarations_mut(&mut self) -> ArenaMut<'_> {
        ArenaMut(&mut self.declarations)
    }
    /// A handle that keeps the address of [`Self::declarations`] from being
    /// reused while it is held, so that the address identifies this arena.
    pub(crate) fn declarations_incarnation(
        &self,
    ) -> std::sync::Weak<celox_sv_syntax::Declarations> {
        std::sync::Arc::downgrade(&self.declarations.declarations)
    }
    /// The token-order index of this file's arenas.
    pub(crate) fn spans(&self) -> &Spans {
        self.declarations.spans()
    }
    /// The expanded token text of this file.
    pub(crate) fn source_text(&self) -> &SourceText {
        &self.spans().text
    }

    pub(crate) fn into_declarations(self) -> celox_sv_syntax::Declarations {
        std::sync::Arc::try_unwrap(self.declarations.declarations)
            .unwrap_or_else(|shared| (*shared).clone())
    }
}

pub(crate) fn parse_source(code: &str, path: &Path) -> Result<SourceTree, AnalyzerError> {
    let declarations = celox_sv_syntax::Declarations::parse(code, path).map_err(parse_error)?;
    one_unit(declarations, path)
}

/// A single file consumed only by execution. A definition that must be
/// discarded is removed with its original trivia before parsing, even
/// when the definition itself is malformed.
pub(crate) fn parse_execution(
    code: &str,
    path: &Path,
    first_modules: bool,
) -> Result<(SourceTree, Vec<String>), AnalyzerError> {
    let mut names = Vec::new();
    let declarations =
        celox_sv_syntax::Declarations::parse_indexed_excluding(code, path, |tokens| {
            if !first_modules {
                return Vec::new();
            }
            let (dropped, duplicates) = later_module_declarations(tokens, &mut Default::default());
            names = duplicates;
            dropped
        })
        .map_err(parse_error)?;
    names.sort();
    names.dedup();
    Ok((one_unit(declarations, path)?, names))
}

fn one_unit(
    declarations: celox_sv_syntax::Declarations,
    path: &Path,
) -> Result<SourceTree, AnalyzerError> {
    let declarations = if binds::any(&declarations) {
        binds::apply(vec![declarations])?
            .pop()
            .expect("one compilation unit")
    } else {
        declarations
    };
    let mut tree = source_tree(declarations, path)?;
    qualify_nested(std::slice::from_mut(&mut tree));
    Ok(tree)
}

pub(crate) fn syntax_error_span(error: &celox_sv_syntax::Error) -> crate::procedural::SourceSpan {
    crate::procedural::SourceSpan {
        path: error.physical.path.clone(),
        start: error.physical.start,
        end: error.physical.end,
        logical_path: error.path.clone(),
        line: error.line,
    }
}

/// Preserve the distinction between malformed and unsupported syntax.
pub(crate) fn parse_error(error: celox_sv_syntax::ParseError) -> AnalyzerError {
    let span = syntax_error_span(&error.diagnostic);
    let inner = match error.kind {
        celox_sv_syntax::ParseErrorKind::MalformedHeader => AnalyzerError::Parse(error.to_string()),
        celox_sv_syntax::ParseErrorKind::UnsupportedSyntax => {
            AnalyzerError::Unsupported(error.to_string())
        }
    };
    inner.with_location(Some(span))
}

fn source_tree(
    declarations: celox_sv_syntax::Declarations,
    path: &Path,
) -> Result<SourceTree, AnalyzerError> {
    let mut tree = SourceTree {
        nested: Default::default(),
        declarations: declarations.into(),
        scope: scopes::View::default(),
        compilation_path: std::sync::Arc::new(path.to_owned()),
        let_parameters: Default::default(),
    };
    scopes::validate_source(&tree)?;
    crate::ast::lets::expand(&mut tree)?;
    Ok(tree)
}

/// [`parse_source`] with only the first of several declarations of a module
/// of one name, and the names of the modules whose later declarations it
/// left out. `declared` holds the modules of the sources before this one and
/// receives the modules of this one. The tokens of the declarations left out
/// are removed before the source is parsed again, so no consumer of the tree
/// sees them.
pub(crate) fn parse_source_with_first_modules(
    code: &str,
    path: &Path,
    declared: &mut fxhash::FxHashSet<String>,
) -> Result<(SourceTree, Vec<String>), AnalyzerError> {
    let (declarations, names) = first_module_declarations(code, path, declared)?;
    Ok((one_unit(declarations, path)?, names))
}

pub(crate) fn parse_preprocessed_units(
    units: &[crate::syntax::PreprocessedUnit],
    first_modules: bool,
) -> Result<Vec<(SourceTree, Vec<String>)>, AnalyzerError> {
    let mut declared = fxhash::FxHashSet::default();
    let (parsed_units, duplicates): (Vec<_>, Vec<_>) = units
        .iter()
        .map(|unit| {
            let (tokens, names) = if first_modules {
                let (dropped, mut names) = later_module_declarations(
                    celox_sv_syntax::TokenSlice::new(&unit.tokens),
                    &mut declared,
                );
                names.sort();
                names.dedup();
                let retained = if dropped.is_empty() {
                    unit.tokens.clone()
                } else {
                    let mut retained = Vec::with_capacity(unit.tokens.len());
                    let mut kept = 0;
                    for range in dropped {
                        retained.extend_from_slice(&unit.tokens[kept..range.start]);
                        kept = range.end;
                    }
                    retained.extend_from_slice(&unit.tokens[kept..]);
                    retained
                };
                (retained, names)
            } else {
                (unit.tokens.clone(), Vec::new())
            };
            let declarations =
                celox_sv_syntax::Declarations::from_tokens(unit.sources.clone(), tokens)
                    .map_err(parse_error)?;
            Ok((declarations, names))
        })
        .collect::<Result<Vec<_>, AnalyzerError>>()?
        .into_iter()
        .unzip();
    let mut trees = binds::apply(parsed_units)?
        .into_iter()
        .zip(units)
        .map(|(unit, source)| source_tree(unit, &source.path))
        .collect::<Result<Vec<_>, _>>()?;
    qualify_nested(&mut trees);
    Ok(trees.into_iter().zip(duplicates).collect())
}

pub(crate) fn parse_units(
    sources: &[(&str, &Path)],
    first_modules: bool,
) -> Result<Vec<(SourceTree, Vec<String>)>, AnalyzerError> {
    let mut declared = fxhash::FxHashSet::default();
    let (units, duplicates): (Vec<_>, Vec<_>) = sources
        .iter()
        .map(|(code, path)| {
            if first_modules {
                first_module_declarations(code, path, &mut declared)
            } else {
                Ok((
                    celox_sv_syntax::Declarations::parse(code, path).map_err(parse_error)?,
                    Vec::new(),
                ))
            }
        })
        .collect::<Result<Vec<_>, AnalyzerError>>()?
        .into_iter()
        .unzip();
    let mut trees = binds::apply(units)?
        .into_iter()
        .zip(sources)
        .map(|(unit, (_, path))| source_tree(unit, path))
        .collect::<Result<Vec<_>, _>>()?;
    qualify_nested(&mut trees);
    Ok(trees.into_iter().zip(duplicates).collect())
}

fn first_module_declarations(
    code: &str,
    path: &Path,
    declared: &mut fxhash::FxHashSet<String>,
) -> Result<(celox_sv_syntax::Declarations, Vec<String>), AnalyzerError> {
    let mut preprocessor = celox_sv_syntax::Preprocessor::new(celox_sv_syntax::Options {
        includes: celox_sv_syntax::IncludePolicy::Ignore,
        ..celox_sv_syntax::Options::default()
    });
    let tokens = preprocessor
        .parser_tokens(code, path)
        .map_err(|diagnostic| {
            parse_error(celox_sv_syntax::ParseError {
                kind: celox_sv_syntax::ParseErrorKind::MalformedHeader,
                diagnostic,
            })
        })?;
    // The declarations are found on the tokens, before anything is parsed,
    // so a declaration left out is not checked either, such as for the
    // implicit nets of its `default_nettype`.
    let (dropped, mut names) =
        later_module_declarations(celox_sv_syntax::TokenSlice::new(&tokens), declared);
    names.sort();
    names.dedup();
    let tokens = if dropped.is_empty() {
        tokens
    } else {
        let mut retained = Vec::with_capacity(tokens.len());
        let mut kept = 0;
        for range in dropped {
            retained.extend_from_slice(&tokens[kept..range.start]);
            kept = range.end;
        }
        retained.extend_from_slice(&tokens[kept..]);
        retained
    };
    let declarations = celox_sv_syntax::Declarations::from_tokens(preprocessor.sources, tokens)
        .map_err(parse_error)?;
    Ok((declarations, names))
}

/// The token ranges of the declarations of modules that `declared` or an
/// earlier declaration in `tokens` already declares, in order, and their
/// names; `declared` receives the names of the others. A declaration runs
/// from `module` to its `endmodule` and label; module prototypes
/// (`extern module`) declare nothing.
fn later_module_declarations(
    tokens: celox_sv_syntax::TokenSlice<'_>,
    declared: &mut fxhash::FxHashSet<String>,
) -> (Vec<std::ops::Range<usize>>, Vec<String>) {
    // Walk module boundaries in token order without allocating a second
    // index of every non-trivia token in the compilation unit.
    let next = |from: usize| {
        tokens
            .range(from..tokens.len())
            .position(|t| !t.is_trivia())
            .map(|i| i + from)
    };
    let prev = |end: usize| tokens.range(0..end).rposition(|t| !t.is_trivia());
    let text = |i: usize| tokens.at(i).text;
    let mut boundaries = tokens.iter().enumerate().filter_map(|(i, token)| {
        (!token.is_trivia() && matches!(token.text, "module" | "macromodule" | "endmodule"))
            .then_some(i)
    });
    let mut dropped = Vec::new();
    let mut names = Vec::new();
    let mut after_label = 0;
    while let Some(start) = boundaries.next() {
        if start < after_label
            || text(start) == "endmodule"
            || prev(start).is_some_and(|i| text(i) == "extern")
        {
            continue;
        }
        let Some(mut at) = next(start + 1) else { break };
        if matches!(text(at), "static" | "automatic") {
            let Some(id) = next(at + 1) else { break };
            at = id;
        }
        let name = text(at);
        // Consume the matching endmodule, past any nested declarations.
        let mut depth = 1usize;
        let Some(mut end) = boundaries.find(|&i| {
            if text(i) == "endmodule" {
                depth -= 1;
            } else {
                depth += 1;
            }
            depth == 0
        }) else {
            break;
        };
        if let Some(colon) = next(end + 1)
            && text(colon) == ":"
        {
            end = next(colon + 1).unwrap_or(colon);
        }
        after_label = end + 1;
        // `\M ` and `M` name the same module (IEEE 1800-2023 5.6.1).
        if !declared.insert(crate::ast::instances::normalize_identifier(name)) {
            // Drop all attribute instances attached to this declaration
            // as well (A.1.2, 5.12).
            let mut first = start;
            while let Some(stop) = prev(first)
                && text(stop) == "*)"
            {
                let Some(open) = tokens
                    .range(0..stop)
                    .rposition(|t| !t.is_trivia() && t.text == "(*")
                else {
                    break;
                };
                first = open;
            }
            dropped.push(first..after_label);
            names.push(name.to_owned());
        }
    }
    (dropped, names)
}

/// Test fixtures calling private scope kernels must issue a native handle too.
#[cfg(test)]
pub(crate) fn parse_scope_fixture(code: &str, path: &Path) -> Result<SourceTree, AnalyzerError> {
    let tree = parse_source(code, path)?;
    let handle = tree
        .root_scopes()?
        .first()
        .copied()
        .ok_or_else(|| AnalyzerError::Parse("fixture needs a root scope".into()))?;
    tree.scoped(handle)
}

#[cfg(test)]
mod tests;
