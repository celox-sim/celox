use fxhash::FxHashMap as HashMap;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

use crate::lexer::lex_quoted;
use crate::{Error, Expansion, Origin, SourceMap, Span, Token, TokenKind, lex};

const MAX_DEPTH: usize = 64;
// IEEE 1800-2023 22.4 requires at least 15 nested include levels.
const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_CONTEXT_DEPTH: usize = MAX_INCLUDE_DEPTH + 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IncludePolicy {
    /// Resolve relative to the including file, then the configured search paths.
    #[default]
    Read,
    /// Explicit compatibility with callers that provide compilation units
    /// independently and previously ignored `include directives.
    Ignore,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub includes: IncludePolicy,
    pub include_paths: Vec<PathBuf>,
    pub strip_comments: bool,
}

#[derive(Clone, Debug)]
struct Formal {
    name: String,
    default: Option<Vec<Token>>,
}

#[derive(Clone, Debug)]
struct Macro {
    formals: Option<Vec<Formal>>,
    body: Vec<Token>,
    definition: Option<Span>,
    builtin: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Preprocessed {
    pub tokens: Vec<Token>,
    /// Active source observations, including define/undef directives that do
    /// not belong in the expanded parser stream. Conservative source-policy
    /// checks can inspect uninvoked definitions without changing parser tokens.
    pub observations: Vec<Token>,
    /// The non-standard source the preprocessor accepted, in source order.
    pub warnings: Vec<PreprocessWarning>,
}

/// Non-standard source that the preprocessor accepts, with what it does
/// instead (see [`PreprocessWarning`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreprocessWarningKind {
    /// Semicolons after the filename of an `` `include `` directive, which
    /// IEEE 1800-2023 22.4 does not allow on its line: they are ignored.
    IncludeTrailingSemicolon,
}

/// Non-standard source that the preprocessor accepted, at `span`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreprocessWarning {
    pub kind: PreprocessWarningKind,
    pub span: Span,
}

impl Preprocessed {
    fn push(&mut self, token: Token, observe: bool) {
        if observe {
            self.observations.push(token.clone());
        }
        self.tokens.push(token);
    }

    fn extend(&mut self, tokens: impl IntoIterator<Item = Token>, observe: bool) {
        for token in tokens {
            self.push(token, observe);
        }
    }

    /// Keep the line breaks of `token`, which the output leaves out, so that
    /// the lines after it keep their numbers in the text view.
    fn push_line_breaks(&mut self, token: &Token) {
        if token.kind == TokenKind::Newline {
            self.tokens.push(token.clone());
            return;
        }
        for _ in token.text.matches('\n') {
            self.tokens.push(Token {
                kind: TokenKind::Newline,
                text: "\n".to_owned(),
                origin: token.origin,
                contributors: vec![token.origin],
                disabled_macros: Default::default(),
            });
        }
    }

    fn merge(&mut self, other: Self) {
        self.tokens.extend(other.tokens);
        self.observations.extend(other.observations);
        self.warnings.extend(other.warnings);
    }

    /// Active text including source macro definitions and undefinitions. This
    /// is a conservative inspection view, not input for a second parser pass.
    pub fn inspection_text(&self) -> String {
        self.observations
            .iter()
            .map(|token| token.text.as_str())
            .collect()
    }

    /// A compatibility view for text-based consumers. Syntax consumers should
    /// use tokens and their original origins instead of parsing this text again.
    /// Separators at expansion boundaries prevent adjacent tokens from merging.
    pub fn text(&self) -> String {
        Self::render_tokens(&self.tokens)
    }

    /// Render a preprocessed token stream to text with separators at expansion
    /// boundaries so adjacent tokens do not merge.
    pub fn render_tokens(tokens: &[Token]) -> String {
        let mut text = String::new();
        let mut previous: Option<&Token> = None;
        for token in tokens {
            if let Some(left) = previous {
                // Authored adjacent tokens already have the right lexical
                // boundaries. Expansion/argument boundaries need a separator:
                // for example, a macro's `-` followed by `-1` must not become
                // a decrement. Explicit token pastes remain a single token.
                let authored_adjacent = left.origin.expansion == token.origin.expansion
                    && left.origin.spelling.file == token.origin.spelling.file
                    && left.origin.spelling.end == token.origin.spelling.start
                    && left.contributors.is_empty()
                    && token.contributors.is_empty();
                // Retained compiler directives require the name immediately
                // after the backtick, even when a macro supplied that name.
                let directive_name = left.text == "`" && token.identifier().is_some();
                // Comments are not terminating whitespace for escaped
                // identifiers (IEEE 1800-2023 5.6.1), and a preceding slash
                // can also join their opening delimiter. Only actual white
                // space safely separates every token kind.
                let whitespace = matches!(token.kind, TokenKind::Whitespace | TokenKind::Newline);
                if left.kind == TokenKind::Comment
                    && left.text.starts_with("//")
                    && token.kind != TokenKind::Newline
                {
                    // An included file may end in a line comment without a
                    // newline; terminate it before rendering its caller.
                    text.push('\n');
                } else if !left.is_trivia() && !whitespace && !authored_adjacent && !directive_name
                {
                    text.push(' ');
                }
            }
            text.push_str(&token.text);
            previous = Some(token);
        }
        text
    }
}

/// One compilation unit: macro definitions and source identities survive across
/// calls to `preprocess`, as required by IEEE 1800-2023 5.6.4 and 22.5.
#[derive(Clone, Debug)]
pub struct Preprocessor {
    pub sources: SourceMap,
    pub options: Options,
    defines: HashMap<String, Macro>,
    context_depth: usize,
    source_encoding: crate::SourceEncoding,
}

impl Default for Preprocessor {
    fn default() -> Self {
        // IEEE 1800-2023 40.3.1. Predefined constants have no authored
        // definition; their tokens are anchored at the real invocation.
        let constants = [
            ("SV_COV_START", "0"),
            ("SV_COV_STOP", "1"),
            ("SV_COV_RESET", "2"),
            ("SV_COV_CHECK", "3"),
            ("SV_COV_MODULE", "10"),
            ("SV_COV_HIER", "11"),
            ("SV_COV_ASSERTION", "20"),
            ("SV_COV_FSM_STATE", "21"),
            ("SV_COV_STATEMENT", "22"),
            ("SV_COV_TOGGLE", "23"),
            ("SV_COV_OVERFLOW", "-2"),
            ("SV_COV_ERROR", "-1"),
            ("SV_COV_NOCOV", "0"),
            ("SV_COV_OK", "1"),
            ("SV_COV_PARTIAL", "2"),
        ];
        Self {
            sources: SourceMap::default(),
            options: Options::default(),
            context_depth: 0,
            source_encoding: crate::SourceEncoding::default(),
            defines: constants
                .into_iter()
                .map(|(name, value)| {
                    (
                        name.to_owned(),
                        Macro {
                            formals: None,
                            body: Vec::new(),
                            definition: None,
                            builtin: Some(value),
                        },
                    )
                })
                .collect(),
        }
    }
}

#[derive(Debug)]
struct Conditional {
    parent: bool,
    active: bool,
    taken: bool,
    saw_else: bool,
    origin: Origin,
}

impl Preprocessor {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    /// Select the encoding policy for included source files.
    pub fn with_source_encoding(mut self, encoding: crate::SourceEncoding) -> Self {
        self.source_encoding = encoding;
        self
    }

    /// Define an empty command-line/tool macro without manufacturing a source
    /// location. Definitions authored in source always retain their real span.
    pub fn define(&mut self, name: impl Into<String>) {
        self.defines.insert(
            name.into(),
            Macro {
                formals: None,
                body: Vec::new(),
                definition: None,
                builtin: None,
            },
        );
    }

    pub fn is_defined(&self, name: &str) -> bool {
        self.defines.contains_key(name)
    }

    pub fn preprocess(
        &mut self,
        code: &str,
        path: impl AsRef<Path>,
    ) -> Result<Preprocessed, Error> {
        self.preprocess_file(code, path.as_ref(), 0, true)
    }

    /// Expand a source into parser tokens and warnings without cloning every
    /// token into `observations`. Every read source and included header is
    /// still recorded in `self.sources`.
    pub fn preprocess_tokens(
        &mut self,
        code: &str,
        path: impl AsRef<Path>,
    ) -> Result<(Vec<Token>, Vec<PreprocessWarning>), Error> {
        let preprocessed = self.preprocess_file(code, path.as_ref(), 0, false)?;
        Ok((preprocessed.tokens, preprocessed.warnings))
    }

    /// Expand a source for a text consumer without retaining a second
    /// token stream for inspection. Keep warnings and macro state just as
    /// in [`Self::preprocess`].
    pub fn preprocess_text(
        &mut self,
        code: &str,
        path: &Path,
    ) -> Result<(String, Vec<PreprocessWarning>), Error> {
        // With no expansion boundaries every token remains adjacent to
        // its original neighbours. A bare CR after a // comment may cause
        // text() to insert a newline, so leave CR handling to that renderer.
        // A file with only literal, retained directives also has no
        // expansion boundaries. Check the complete word after each
        // backtick. Treat comments and quoted backticks conservatively.
        let mut conditional = false;
        if !self.options.strip_comments
            && !code.contains('\r')
            && code.split('`').skip(1).all(|tail| {
                let name = tail
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or_default();
                if matches!(name, "ifdef" | "ifndef" | "elsif" | "else" | "endif") {
                    conditional = true;
                    true
                } else {
                    retained_directive(name)
                }
            })
        {
            let file = self.sources.add(path, code);
            if conditional {
                let input = crate::lexer::conditional_text(&self.sources, file)?;
                let source = self.process(input, 0, false)?;
                return Ok((source.text(), source.warnings));
            }
            crate::lexer::check(&self.sources, file)?;
            return Ok((code.to_owned(), Vec::new()));
        }
        let source = self.preprocess_file(code, path, 0, false)?;
        Ok((source.text(), source.warnings))
    }

    /// The token stream for a parser that needs no source observations
    /// or preprocessor warnings. Retained directives and literal `` `line ``
    /// directives keep their original tokens. Apply the latter to the
    /// source map, using only directive tokens outside comments and strings.
    pub fn parser_tokens(&mut self, code: &str, path: &Path) -> Result<Vec<Token>, Error> {
        self.parser_input(code, path, crate::lexer::Mode::Source)
    }

    pub(crate) fn parser_input(
        &mut self,
        code: &str,
        path: &Path,
        mode: crate::lexer::Mode,
    ) -> Result<Vec<Token>, Error> {
        if self.options.strip_comments {
            return self
                .preprocess_file(code, path, 0, false)
                .map(|source| source.tokens);
        }
        let file = self.sources.add(path, code);
        let (tokens, directives) = crate::lexer::for_parser(&mut self.sources, file, mode)?;
        // Classify the whole stream before mutating the source map. A
        // later macro needs the same tokens and original directive order.
        let input = crate::TokenSlice::for_input(&self.sources, &tokens);
        if !directives.iter().all(|&i| {
            input.at(i).text == "`"
                && input
                    .get(i + 1)
                    .is_some_and(|name| parser_directive(name.text))
        }) {
            // Spelling-changing directives preclude indexing in the lexer.
            debug_assert!(self.sources.token_spans.is_empty());
            return self.process(tokens, 0, false).map(|source| source.tokens);
        }
        for i in directives {
            let input = crate::TokenSlice::for_input(&self.sources, &tokens);
            if input.at(i + 1).text == "line" {
                let origin = input.at(i).origin;
                let start = i + 2;
                let end = input
                    .range(start..input.len())
                    .position(|t| t.kind == TokenKind::Newline)
                    .map_or(input.len(), |len| start + len);
                // Only reconstruct literal `line arguments when the tokens
                // have no owned spellings. Keep the same remapping logic.
                let args;
                let line = if self.sources.token_spans.is_empty() {
                    &tokens[start..end]
                } else {
                    args = input
                        .range(start..end)
                        .map(crate::TokenView::source_token)
                        .collect::<Vec<_>>();
                    &args
                };
                self.update_line(origin, line)?;
            }
        }
        Ok(tokens)
    }

    fn update_line(&mut self, origin: Origin, line_tokens: &[Token]) -> Result<(), Error> {
        let span = self.sources.invocation(origin);
        let source = &self.sources.file(span.file).text;
        let line_start = source[..span.start].rfind('\n').map_or(0, |at| at + 1);
        if !source[line_start..span.start]
            .bytes()
            .all(|b| b.is_ascii_whitespace())
            || line_tokens.iter().any(|t| t.kind == TokenKind::Comment)
        {
            return Err(self.error(origin, "only whitespace may share a `line directive line"));
        }
        let args = significant(line_tokens);
        let [line, filename, level] = args.as_slice() else {
            return Err(self.error(origin, "expected `line number \"filename\" level"));
        };
        let line = line
            .text
            .parse::<usize>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| self.error(origin, "invalid `line number"))?;
        if filename.kind != TokenKind::String || !matches!(level.text.as_str(), "0" | "1" | "2") {
            return Err(self.error(origin, "invalid `line filename or level"));
        }
        let filename = self.filename(filename)?;
        self.sources
            .set_line(self.sources.invocation(origin), line, filename.into())?;

        Ok(())
    }

    fn preprocess_file(
        &mut self,
        code: &str,
        path: &Path,
        depth: usize,
        observe: bool,
    ) -> Result<Preprocessed, Error> {
        let file = self.sources.add(path, code);
        let tokens = lex(&self.sources, file)?;
        self.process(tokens, depth, observe)
    }

    fn process(
        &mut self,
        input: Vec<Token>,
        include_depth: usize,
        observe: bool,
    ) -> Result<Preprocessed, Error> {
        if self.context_depth >= MAX_CONTEXT_DEPTH
            && let Some(first) = input.first()
        {
            return Err(self.error(
                first.origin,
                "recursive preprocessing context limit exceeded",
            ));
        }
        self.context_depth += 1;
        let result = self.process_inner(input, include_depth, observe);
        self.context_depth -= 1;
        result
    }

    fn process_inner(
        &mut self,
        input: Vec<Token>,
        include_depth: usize,
        observe: bool,
    ) -> Result<Preprocessed, Error> {
        // Replacements are pushed onto the front of a queue. Rescanning can
        // consume following original tokens without shifting the remaining
        // source for every macro invocation.
        let mut tokens = VecDeque::from(input);
        let mut output = Preprocessed::default();
        // A compilation unit with sparse macros retains most of its
        // tokens. Repeatedly growing the output copies the full stream
        // while the input queue is still live.
        if !observe && self.context_depth == 1 && tokens.len() >= 4096 {
            output.tokens.reserve_exact(tokens.len());
        }
        let mut conditions: Vec<Conditional> = Vec::new();
        while let Some(token) = tokens.pop_front() {
            let active = conditions.last().is_none_or(|condition| condition.active);
            if token.text != "`" {
                if active {
                    if matches!(token.text.as_str(), "``" | "`\"" | "`\"\"\"" | "`\\`\"") {
                        return Err(
                            self.error(token.origin, "macro operator outside a macro replacement")
                        );
                    }
                    if self.options.strip_comments && token.kind == TokenKind::Comment {
                        output.push(space(&token), observe);
                    } else {
                        output.push(token, observe);
                    }
                } else {
                    output.push_line_breaks(&token);
                }
                continue;
            }
            let origin = token.origin;
            let Some(name_token) = tokens.pop_front() else {
                return Err(self.error(origin, "expected a directive or macro name after `"));
            };
            let Some(name) = name_token.identifier() else {
                return Err(self.error(origin, "expected a directive or macro name after `"));
            };
            let name = name.to_owned();
            match name.as_str() {
                "ifdef" | "ifndef" => {
                    let test = self.condition(&mut tokens, origin)?;
                    let test = if name == "ifndef" { !test } else { test };
                    conditions.push(Conditional {
                        parent: active,
                        active: active && test,
                        taken: test,
                        saw_else: false,
                        origin,
                    });
                }
                "elsif" => {
                    let test = self.condition(&mut tokens, origin)?;
                    let Some(condition) = conditions.last_mut() else {
                        return Err(self.error(origin, "`elsif without `ifdef"));
                    };
                    if condition.saw_else {
                        return Err(self.error(origin, "`elsif after `else"));
                    }
                    condition.active = condition.parent && !condition.taken && test;
                    condition.taken |= test;
                }
                "else" => {
                    let Some(condition) = conditions.last_mut() else {
                        return Err(self.error(origin, "`else without `ifdef"));
                    };
                    if condition.saw_else {
                        return Err(self.error(origin, "duplicate `else"));
                    }
                    condition.active = condition.parent && !condition.taken;
                    condition.taken = true;
                    condition.saw_else = true;
                }
                "endif" => {
                    if conditions.pop().is_none() {
                        return Err(self.error(origin, "`endif without `ifdef"));
                    }
                }
                "define" => {
                    let (line, original) = definition_line(&mut tokens);
                    for token in &original {
                        output.push_line_breaks(token);
                    }
                    if active {
                        self.define_source(&line, origin)?;
                        if observe {
                            output.observations.extend([token, name_token]);
                            output.observations.extend(original);
                        }
                    }
                }
                "undef" => {
                    let mut original = vec![token, name_token];
                    while tokens.front().is_some_and(Token::is_trivia) {
                        original.push(tokens.pop_front().unwrap());
                    }
                    let Some(identifier) = tokens.pop_front() else {
                        return Err(self.error(origin, "expected macro name after `undef"));
                    };
                    let Some(name) = identifier.identifier() else {
                        return Err(self.error(origin, "expected macro name after `undef"));
                    };
                    if active {
                        self.defines.remove(name);
                        if observe {
                            original.push(identifier);
                            output.observations.extend(original);
                        }
                    }
                }
                "undefineall" => {
                    if active {
                        self.defines.clear();
                        if observe {
                            output.observations.extend([token, name_token]);
                        }
                    }
                }
                "include" => {
                    // A directive produced by a macro ends with that expansion,
                    // not with a later invocation on the same source line.
                    let line = if let Some(expansion) = origin.expansion {
                        let mut line = Vec::new();
                        while tokens
                            .front()
                            .is_some_and(|token| token.origin.expansion == Some(expansion))
                        {
                            line.push(tokens.pop_front().unwrap());
                        }
                        line
                    } else {
                        take_line(&mut tokens)
                    };
                    let line = if active {
                        let line = without_trailing_semicolons(line, &mut output.warnings);
                        self.validate_include(&line, origin)?;
                        line
                    } else {
                        line
                    };
                    if active && self.options.includes == IncludePolicy::Read {
                        if include_depth >= MAX_INCLUDE_DEPTH {
                            return Err(self.error(origin, "include nesting limit exceeded"));
                        }
                        let expanded = self.process(line, include_depth, false)?;
                        let argument = significant(&expanded.tokens);
                        let filename = match argument.as_slice() {
                            [token] if token.kind == TokenKind::String => {
                                Some(self.filename(token)?)
                            }
                            items
                                if items.first().is_some_and(|t| t.text == "<")
                                    && items.last().is_some_and(|t| t.text == ">") =>
                            {
                                Some(
                                    items[1..items.len() - 1]
                                        .iter()
                                        .map(|t| t.text.as_str())
                                        .collect(),
                                )
                            }
                            _ => None,
                        }
                        .ok_or_else(|| {
                            self.error(
                                origin,
                                "expected a quoted or angle-bracket include filename",
                            )
                        })?;
                        let including = &self.sources.file(origin.spelling.file).path;
                        let mut candidates =
                            vec![including.parent().unwrap_or(Path::new("")).join(&filename)];
                        candidates.extend(
                            self.options
                                .include_paths
                                .iter()
                                .map(|path| path.join(&filename)),
                        );
                        let Some(path) = candidates
                            .into_iter()
                            .find(|candidate| candidate.exists() && !candidate.is_dir())
                        else {
                            return Err(
                                self.error(origin, format!("include file `{filename}` not found"))
                            );
                        };
                        let code = self.source_encoding.read(&path).map_err(|error| {
                            self.error(
                                origin,
                                format!("cannot read include `{}`: {error}", path.display()),
                            )
                        })?;
                        output.merge(self.preprocess_file(
                            &code,
                            &path,
                            include_depth + 1,
                            observe,
                        )?);
                    } else if active {
                        output.push(space(&token), observe);
                    }
                }
                "line" if active => {
                    let line_tokens = take_line(&mut tokens);
                    self.update_line(origin, &line_tokens)?;
                    output.extend([token, name_token], observe);
                    output.extend(line_tokens, observe);
                }
                name if passthrough(name) => {
                    if active {
                        // IEEE 1800-2023 22.11 requires a pragma name, even
                        // when the implementation does not recognize it.
                        if name == "pragma"
                            && tokens
                                .iter()
                                .take_while(|token| token.kind != TokenKind::Newline)
                                .all(Token::is_trivia)
                        {
                            return Err(self.error(origin, "expected a name after `pragma"));
                        }
                        output.extend([token, name_token], observe);
                    }
                }
                "__FILE__" | "__LINE__" if active => {
                    let span = self.sources.invocation(origin);
                    let (path, line, _) = self.sources.logical_location(span);
                    let (kind, text) = if name == "__FILE__" {
                        (
                            TokenKind::String,
                            format!(
                                "\"{}\"",
                                path.to_string_lossy()
                                    .replace('\\', "\\\\")
                                    .replace('"', "\\\"")
                            ),
                        )
                    } else {
                        (TokenKind::Number, line.to_string())
                    };
                    output.push(
                        Token {
                            kind,
                            text,
                            origin,
                            contributors: vec![origin],
                            disabled_macros: token.disabled_macros,
                        },
                        observe,
                    );
                }
                _ if !active => {}
                _ => {
                    let Some(definition) = self.defines.get(&name).cloned() else {
                        return Err(self.error(origin, format!("undefined macro `{name}`")));
                    };
                    if self.sources.expansion_depth(origin) >= MAX_DEPTH
                        || token.disabled_macros.contains(&name)
                    {
                        return Err(
                            self.error(origin, format!("recursive expansion of macro `{name}`"))
                        );
                    }
                    let expansion = self.sources.add_expansion(Expansion {
                        name: name.clone(),
                        invocation: origin,
                        definition: definition.definition,
                    });
                    if let Some(value) = definition.builtin {
                        let mut temporary = SourceMap::default();
                        let file = temporary.add("<predefined macro>", value);
                        for mut generated in
                            lex(&temporary, file).expect("coverage constants are valid tokens")
                        {
                            generated.origin = Origin {
                                spelling: origin.spelling,
                                expansion: Some(expansion),
                            };
                            generated.contributors = vec![origin];
                            output.push(generated, observe);
                        }
                        continue;
                    }
                    let mut actuals = HashMap::default();
                    if let Some(formals) = &definition.formals {
                        let Some(opening) = take_nontrivia(&mut tokens) else {
                            return Err(self.error(
                                origin,
                                format!("macro `{name}` requires an argument list"),
                            ));
                        };
                        if opening.text != "(" {
                            return Err(self.error(
                                origin,
                                format!("macro `{name}` requires an argument list"),
                            ));
                        }
                        let mut group = vec![opening];
                        let mut nesting = 1;
                        while let Some(next) = tokens.pop_front() {
                            if next.text == "(" {
                                nesting += 1;
                            }
                            if next.text == ")" {
                                nesting -= 1;
                            }
                            group.push(next);
                            if nesting == 0 {
                                break;
                            }
                        }
                        let (arguments, _) = self.arguments(&group, 0, origin)?;
                        let arguments = if formals.is_empty()
                            && arguments.len() == 1
                            && significant(&arguments[0]).is_empty()
                        {
                            Vec::new()
                        } else {
                            arguments
                        };
                        if arguments.len() > formals.len() {
                            return Err(self
                                .error(origin, format!("too many arguments for macro `{name}`")));
                        }
                        for (index, formal) in formals.iter().enumerate() {
                            let argument = match arguments.get(index) {
                                Some(argument) if !significant(argument).is_empty() => {
                                    trimmed(argument).to_vec()
                                }
                                Some(_) => formal.default.clone().unwrap_or_default(),
                                None => formal.default.clone().ok_or_else(|| {
                                    self.error(
                                        origin,
                                        format!(
                                            "missing argument `{}` for macro `{name}`",
                                            formal.name
                                        ),
                                    )
                                })?,
                            };
                            actuals.insert(formal.name.clone(), argument);
                        }
                    }
                    let mut replaced = Vec::with_capacity(definition.body.len());
                    let disabled = token.disabled_macros.with(&name);
                    for body_token in &definition.body {
                        if let Some(argument) = body_token
                            .identifier()
                            .and_then(|identifier| actuals.get(identifier))
                        {
                            replaced.extend(argument.iter().cloned().map(|mut actual| {
                                actual.origin.expansion = Some(expansion);
                                actual.disabled_macros.append(&token.disabled_macros);
                                actual
                            }));
                        } else {
                            let mut body_token = body_token.clone();
                            body_token.origin.expansion = Some(expansion);
                            if body_token.kind == TokenKind::String
                                && !body_token.text.starts_with("\"\"\"")
                            {
                                let text =
                                    body_token.text.replace("\\\r\n", "").replace("\\\n", "");
                                if text != body_token.text {
                                    body_token.contributors.push(body_token.origin);
                                    body_token.text = text;
                                }
                            }
                            body_token.disabled_macros = disabled.clone();
                            replaced.push(body_token);
                        }
                    }
                    let (replaced, open_comment) = self.paste(replaced, include_depth)?;
                    let quoted = self.stringify(replaced, include_depth)?;
                    // A one-line comment the replacement ends in runs to the
                    // end of the line the usage is on.
                    if open_comment {
                        while tokens
                            .front()
                            .is_some_and(|token| token.kind != TokenKind::Newline)
                        {
                            tokens.pop_front();
                        }
                    }
                    for token in quoted.into_iter().rev() {
                        tokens.push_front(token);
                    }
                }
            }
        }
        if let Some(condition) = conditions.first() {
            return Err(self.error(
                condition.origin,
                "unterminated conditional compilation directive",
            ));
        }
        Ok(output)
    }

    fn validate_include(&self, line: &[Token], origin: Origin) -> Result<(), Error> {
        let significant = significant(line);
        let valid = match significant.as_slice() {
            [token] if token.kind == TokenKind::String => !token.text.starts_with("\"\"\""),
            items if items.first().is_some_and(|t| t.text == "<") => {
                items.len() > 2
                    && items.last().is_some_and(|t| t.text == ">")
                    && !items[1..items.len() - 1]
                        .iter()
                        .any(|t| matches!(t.text.as_str(), "<" | ">"))
            }
            [tick, name, rest @ ..] if tick.text == "`" && name.identifier().is_some() => {
                if rest.is_empty() {
                    true
                } else if rest[0].text == "(" {
                    let opening = line.iter().position(|t| std::ptr::eq(t, rest[0])).unwrap();
                    let (_, end) = self.arguments(line, opening, origin)?;
                    trimmed(&line[end..]).is_empty()
                } else {
                    false
                }
            }
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(self.error(
                origin,
                "expected only an include filename or filename macro on the directive line",
            ))
        }
    }

    fn filename(&self, token: &Token) -> Result<String, Error> {
        let text = token
            .text
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .filter(|_| !token.text.starts_with("\"\"\""))
            .ok_or_else(|| self.error(token.origin, "expected a quoted filename"))?;
        let mut chars = text.chars().peekable();
        let mut result = String::new();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                result.push(ch);
                continue;
            }
            let Some(escaped) = chars.next() else {
                return Err(self.error(token.origin, "unterminated filename escape"));
            };
            let ch = match escaped {
                '\n' => continue,
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    continue;
                }
                'n' => '\n',
                't' => '\t',
                'v' => '\u{b}',
                'f' => '\u{c}',
                'a' => '\u{7}',
                '0'..='7' | 'x' => {
                    let radix = if escaped == 'x' { 16 } else { 8 };
                    let mut digits = if escaped == 'x' {
                        String::new()
                    } else {
                        escaped.to_string()
                    };
                    let limit = if radix == 16 { 2 } else { 3 };
                    while digits.len() < limit && chars.peek().is_some_and(|ch| ch.is_digit(radix))
                    {
                        digits.push(chars.next().unwrap());
                    }
                    let value = u8::from_str_radix(&digits, radix)
                        .map_err(|_| self.error(token.origin, "invalid filename escape"))?;
                    if !value.is_ascii() {
                        return Err(self.error(
                            token.origin,
                            "non-ASCII byte escape in filename is not supported",
                        ));
                    }
                    char::from(value)
                }
                ch => ch,
            };
            if ch == '\0' {
                return Err(self.error(token.origin, "NUL in filename"));
            }
            result.push(ch);
        }
        Ok(result)
    }

    fn define_source(&mut self, line: &[Token], origin: Origin) -> Result<(), Error> {
        let start = skip_trivia(line, 0);
        let Some(token) = line.get(start) else {
            return Err(self.error(origin, "expected macro name after `define"));
        };
        let Some(name) = token.identifier() else {
            return Err(self.error(token.origin, "invalid macro name"));
        };
        if directive(name) || matches!(name, "__FILE__" | "__LINE__") {
            return Err(self.error(
                token.origin,
                "cannot redefine a compiler directive or predefined macro",
            ));
        }
        let mut at = start + 1;
        if token.kind == TokenKind::EscapedIdentifier
            && line
                .get(at)
                .is_some_and(|t| t.kind == TokenKind::Whitespace && t.text.len() == 1)
        {
            at += 1;
        }
        let formals = if line.get(at).is_some_and(|t| t.text == "(") {
            let (arguments, next) = self.arguments(line, at, origin)?;
            at = next;
            let mut formals: Vec<Formal> = Vec::new();
            if !(arguments.len() == 1 && significant(&arguments[0]).is_empty()) {
                for argument in arguments {
                    let items = significant(&argument);
                    let Some(token) = items.first() else {
                        return Err(self.error(origin, "empty macro formal argument"));
                    };
                    if token.kind != TokenKind::Identifier {
                        return Err(
                            self.error(token.origin, "macro formal must be a simple identifier")
                        );
                    }
                    let name = token.text.clone();
                    if formals.iter().any(|formal| formal.name == name) {
                        return Err(self.error(token.origin, "duplicate macro formal argument"));
                    }
                    let default = if items.len() == 1 {
                        None
                    } else {
                        if items[1].text != "=" {
                            return Err(
                                self.error(items[1].origin, "expected = in macro formal argument")
                            );
                        }
                        let equals = argument.iter().position(|t| t.text == "=").unwrap();
                        Some(trimmed(&argument[equals + 1..]).to_vec())
                    };
                    formals.push(Formal { name, default });
                }
            }
            Some(formals)
        } else {
            None
        };
        let body = trimmed(&line[at..]).to_vec();
        self.defines.insert(
            name.to_owned(),
            Macro {
                formals,
                body,
                definition: Some(token.origin.spelling),
                builtin: None,
            },
        );
        Ok(())
    }

    fn arguments(
        &self,
        tokens: &[Token],
        opening: usize,
        origin: Origin,
    ) -> Result<(Vec<Vec<Token>>, usize), Error> {
        let mut arguments = Vec::new();
        let mut argument = Vec::new();
        let mut delimiters = vec![")"];
        let mut at = opening + 1;
        while let Some(token) = tokens.get(at) {
            match token.text.as_str() {
                "(" => delimiters.push(")"),
                "[" => delimiters.push("]"),
                "{" => delimiters.push("}"),
                ")" | "]" | "}" => {
                    if delimiters.pop() != Some(token.text.as_str()) {
                        return Err(
                            self.error(token.origin, "unbalanced delimiter in macro arguments")
                        );
                    }
                    if delimiters.is_empty() {
                        arguments.push(argument);
                        return Ok((arguments, at + 1));
                    }
                }
                "," if delimiters.len() == 1 => {
                    arguments.push(std::mem::take(&mut argument));
                    at += 1;
                    continue;
                }
                _ => {}
            }
            argument.push(token.clone());
            at += 1;
        }
        Err(self.error(origin, "unterminated macro argument list"))
    }

    fn condition(&self, tokens: &mut VecDeque<Token>, origin: Origin) -> Result<bool, Error> {
        let Some(token) = take_nontrivia(tokens) else {
            return Err(self.error(origin, "expected conditional macro name"));
        };
        if token.text == "(" {
            return Err(self.error(
                token.origin,
                "SystemVerilog-2023 conditional macro expressions are not supported yet",
            ));
        }
        let Some(name) = token.identifier() else {
            return Err(self.error(token.origin, "expected conditional macro name"));
        };
        Ok(self.defines.contains_key(name))
    }

    /// Join the tokens around each `` of a macro replacement. The flag tells
    /// that the replacement ends inside a one-line comment the operator
    /// built, which the text after the macro usage continues.
    fn paste(
        &mut self,
        tokens: Vec<Token>,
        include_depth: usize,
    ) -> Result<(Vec<Token>, bool), Error> {
        let mut result: Vec<Token> = Vec::new();
        let mut remaining = VecDeque::from(tokens);
        let mut quoted = false;
        let mut open_comment = false;
        while let Some(token) = remaining.pop_front() {
            if token.text != "``" {
                if matches!(token.text.as_str(), "`\"" | "`\"\"\"") {
                    quoted = !quoted;
                }
                result.push(token);
                continue;
            }
            // `` only removes the delimiter, not surrounding authored spaces.
            if result.last().is_some_and(|token| !token.is_trivia())
                && remaining
                    .front()
                    .is_some_and(|token| !token.is_trivia() && token.text != "``")
            {
                // `` delimits lexical tokens (22.5.1), so a usage of a
                // defined macro on either side of the operator is expanded
                // before joining (`` `PREFIX``_name ``, `` foo```SUFFIX ``,
                // `` `ID(foo)``_bar ``). An undefined name on the left stays
                // part of the macro name being built (`` `NAME_``suffix ``).
                if let Some(start) = self.lhs_macro_start(&result)
                    && (!quoted || !result[start..].iter().any(is_macro_quote_operator))
                {
                    let usage: Vec<Token> = result.drain(start..).collect();
                    result.extend(self.process(usage, include_depth, false)?.tokens);
                    remaining.push_front(token);
                    continue;
                }
                if let Some(len) = self.rhs_macro_len(&remaining)
                    && (!quoted || !remaining.iter().take(len).any(is_macro_quote_operator))
                {
                    let usage: Vec<Token> = remaining.drain(..len).collect();
                    let expanded = self.process(usage, include_depth, false)?.tokens;
                    for expanded_token in expanded.into_iter().rev() {
                        remaining.push_front(expanded_token);
                    }
                    remaining.push_front(token);
                    continue;
                }
                let left = result.pop().unwrap();
                let right = remaining.pop_front().unwrap();
                let mut text = format!("{}{}", left.text, right.text);
                if !quoted && left.text == "/" && right.text.starts_with('/') {
                    // The operator may also build the delimiter of a
                    // one-line comment (`` /``/ text ``), which runs to the
                    // end of its line as in source text (5.4): the newline
                    // of a continued definition, or else past the
                    // replacement.
                    loop {
                        match remaining.front() {
                            Some(next_token) if next_token.kind == TokenKind::Newline => break,
                            Some(_) => {
                                let next_token = remaining.pop_front().unwrap();
                                if next_token.text != "``" {
                                    text.push_str(&next_token.text);
                                }
                            }
                            None => {
                                open_comment = true;
                                break;
                            }
                        }
                    }
                } else if !quoted && left.text == "/" && right.text.starts_with('*') {
                    // Or the delimiters of a block comment
                    // (`` /``* text *``/ ``), which runs to its end.
                    while !text[2..].contains("*/") {
                        let Some(next_token) = remaining.pop_front() else {
                            return Err(self.error(
                                token.origin,
                                "invalid token paste: unterminated block comment",
                            ));
                        };
                        if next_token.text != "``" {
                            text.push_str(&next_token.text);
                        }
                    }
                }
                let mut temporary = SourceMap::default();
                let file = temporary.add("<token paste>", text.as_str());
                let pasted = if quoted {
                    lex_quoted(&temporary, file)
                } else {
                    lex(&temporary, file)
                }
                .map_err(|error| {
                    self.error(
                        token.origin,
                        format!("invalid token paste: {}", error.message),
                    )
                })?;
                for mut pasted in pasted {
                    if matches!(pasted.text.as_str(), "`\"" | "`\"\"\"") {
                        quoted = !quoted;
                    }
                    let anchor = if pasted.origin.spelling.start < left.text.len() {
                        &left
                    } else {
                        &right
                    };
                    pasted.origin = anchor.origin;
                    pasted.contributors = vec![left.origin, right.origin];
                    pasted
                        .contributors
                        .extend(left.contributors.iter().chain(&right.contributors).copied());
                    pasted.disabled_macros = left.disabled_macros.clone();
                    pasted.disabled_macros.append(&right.disabled_macros);
                    result.push(pasted);
                }
            }
        }
        Ok((result, open_comment))
    }

    /// Whether `name` is a defined macro that takes an argument list, directly
    /// or through an object-like alias chain.
    fn is_function_like_macro<'a>(&'a self, mut name: &'a str) -> bool {
        let mut depth = 0;
        while let Some(definition) = self.defines.get(name) {
            if definition.formals.is_some() {
                return true;
            }
            let items = significant(&definition.body);
            if let &[tick, target] = items.as_slice()
                && tick.text == "`"
                && let Some(next) = target.identifier()
                && depth < MAX_DEPTH
            {
                name = next;
                depth += 1;
            } else {
                return false;
            }
        }
        false
    }

    /// Whether `` `name `` is an active object-like or predefined macro that
    /// may be expanded without an argument list.
    fn is_expandable_object_macro(&self, tick: &Token, name: &Token) -> bool {
        name.identifier().is_some_and(|identifier| {
            matches!(identifier, "__FILE__" | "__LINE__")
                || (!tick
                    .disabled_macros
                    .iter()
                    .any(|disabled| disabled == identifier)
                    && !name
                        .disabled_macros
                        .iter()
                        .any(|disabled| disabled == identifier)
                    && self
                        .defines
                        .get(identifier)
                        .is_some_and(|definition| definition.formals.is_none())
                    && !self.is_function_like_macro(identifier))
        })
    }

    /// Whether `` `name `` names an active function-like macro (or an alias
    /// expanding to one).
    fn is_expandable_function_macro(&self, tick: &Token, name: &Token) -> bool {
        name.identifier().is_some_and(|identifier| {
            !tick
                .disabled_macros
                .iter()
                .any(|disabled| disabled == identifier)
                && !name
                    .disabled_macros
                    .iter()
                    .any(|disabled| disabled == identifier)
                && self.is_function_like_macro(identifier)
        })
    }

    /// Starting index in `tokens` of a defined macro usage ending at the last
    /// token, either object-like (`` `NAME ``) or function-like
    /// (`` `NAME(...) ``).
    fn lhs_macro_start(&self, tokens: &[Token]) -> Option<usize> {
        let last = tokens.last()?;
        if last.text == ")" {
            let mut depth = 0usize;
            let mut open = None;
            for (index, token) in tokens.iter().enumerate().rev() {
                if token.text == ")" {
                    depth += 1;
                } else if token.text == "(" {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(index);
                        break;
                    }
                }
            }
            let open = open?;
            let mut name_end = open;
            while name_end > 0 && tokens[name_end - 1].is_trivia() {
                name_end -= 1;
            }
            if name_end < 2 {
                return None;
            }
            let name = &tokens[name_end - 1];
            let tick = &tokens[name_end - 2];
            return (tick.text == "`" && self.is_expandable_function_macro(tick, name))
                .then_some(name_end - 2);
        }
        let [.., tick, name] = tokens else {
            return None;
        };
        (tick.text == "`" && self.is_expandable_object_macro(tick, name))
            .then_some(tokens.len() - 2)
    }

    /// Number of leading tokens in `tokens` forming a defined macro usage,
    /// either object-like (`` `NAME ``) or function-like (`` `NAME(...) ``).
    fn rhs_macro_len(&self, tokens: &VecDeque<Token>) -> Option<usize> {
        let tick = tokens.front()?;
        if tick.text != "`" {
            return None;
        }
        let name = tokens.get(1)?;
        if self.is_expandable_object_macro(tick, name) {
            return Some(2);
        }
        if !self.is_expandable_function_macro(tick, name) {
            return None;
        }
        let mut at = 2;
        while tokens.get(at).is_some_and(Token::is_trivia) {
            at += 1;
        }
        if tokens.get(at).is_none_or(|token| token.text != "(") {
            return None;
        }
        let mut depth = 0usize;
        while let Some(token) = tokens.get(at) {
            if token.text == "(" {
                depth += 1;
            } else if token.text == ")" {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            at += 1;
        }
        None
    }

    fn stringify(&mut self, tokens: Vec<Token>, include_depth: usize) -> Result<Vec<Token>, Error> {
        let mut result = Vec::new();
        let mut at = 0;
        while at < tokens.len() {
            if tokens[at].text == "`\"\"\"" {
                return Err(self.error(
                    tokens[at].origin,
                    "triple-quoted macro stringification is not supported yet",
                ));
            }
            if tokens[at].text == "`\\`\"" {
                return Err(self.error(
                    tokens[at].origin,
                    "macro escaped quote outside stringification",
                ));
            }
            if tokens[at].text != "`\"" {
                result.push(tokens[at].clone());
                at += 1;
                continue;
            }
            let opening = &tokens[at];
            let start = at + 1;
            at = start;
            while at < tokens.len() && tokens[at].text != "`\"" {
                at += 1;
            }
            if at == tokens.len() {
                return Err(self.error(opening.origin, "unterminated macro stringification"));
            }
            let content = tokens[start..at]
                .iter()
                .cloned()
                .map(|mut token| {
                    if token.text == "`\\`\"" {
                        token.text = "\\\"".to_owned();
                    }
                    token
                })
                .collect::<Vec<_>>();
            let expanded = self.process(content, include_depth, false)?;
            let text: String = expanded
                .tokens
                .iter()
                .filter(|token| token.kind != TokenKind::Newline || token.contributors.is_empty())
                .map(|t| t.text.as_str())
                .collect();
            if text.contains('\n') || text.contains('\r') {
                return Err(self.error(opening.origin, "newline in macro stringification"));
            }
            let quoted = format!("\"{text}\"");
            let mut temporary = SourceMap::default();
            let file = temporary.add("<macro stringification>", quoted.as_str());
            let checked = lex(&temporary, file).map_err(|error| {
                self.error(
                    opening.origin,
                    format!("invalid macro stringification: {}", error.message),
                )
            })?;
            if checked.len() != 1 || checked[0].kind != TokenKind::String {
                return Err(self.error(
                    opening.origin,
                    "macro stringification does not form a string literal",
                ));
            }
            result.push(Token {
                kind: TokenKind::String,
                text: quoted,
                origin: opening.origin,
                contributors: expanded
                    .tokens
                    .iter()
                    .flat_map(|t| std::iter::once(t.origin).chain(t.contributors.iter().copied()))
                    .collect(),
                disabled_macros: opening.disabled_macros.clone(),
            });
            at += 1;
        }
        Ok(result)
    }

    fn error(&self, origin: Origin, message: impl Into<String>) -> Error {
        self.sources.error(origin, message)
    }
}

fn is_macro_quote_operator(token: &Token) -> bool {
    matches!(token.text.as_str(), "`\"" | "`\"\"\"" | "`\\`\"")
}

fn skip_trivia(tokens: &[Token], mut at: usize) -> usize {
    while tokens.get(at).is_some_and(Token::is_trivia) {
        at += 1;
    }
    at
}
/// The line of an `` `include `` directive without the semicolons after its
/// filename, which IEEE 1800-2023 22.4 does not allow there but some
/// testbenches write (`` `include "uvm_macros.svh"; ``): the first of them
/// is reported in `warnings`. A line that has anything else after the
/// semicolons keeps them, and so fails as any other text there does.
fn without_trailing_semicolons(
    line: Vec<Token>,
    warnings: &mut Vec<PreprocessWarning>,
) -> Vec<Token> {
    let significant: Vec<usize> = line
        .iter()
        .enumerate()
        .filter(|(_, token)| !token.is_trivia())
        .map(|(index, _)| index)
        .collect();
    let semicolons = significant
        .iter()
        .rev()
        .take_while(|&&index| line[index].text == ";")
        .count();
    if semicolons == 0 || semicolons == significant.len() {
        return line;
    }
    let first = significant[significant.len() - semicolons];
    warnings.push(PreprocessWarning {
        kind: PreprocessWarningKind::IncludeTrailingSemicolon,
        span: line[first].origin.spelling,
    });
    line.into_iter()
        .enumerate()
        .filter(|(index, token)| *index < first || token.is_trivia())
        .map(|(_, token)| token)
        .collect()
}

fn significant(tokens: &[Token]) -> Vec<&Token> {
    tokens.iter().filter(|t| !t.is_trivia()).collect()
}
fn trimmed(tokens: &[Token]) -> &[Token] {
    let start = skip_trivia(tokens, 0);
    let end = tokens
        .iter()
        .rposition(|t| !t.is_trivia())
        .map_or(start, |i| i + 1);
    &tokens[start..end]
}
fn space(token: &Token) -> Token {
    Token {
        text: " ".to_owned(),
        kind: TokenKind::Whitespace,
        origin: token.origin,
        contributors: std::iter::once(token.origin)
            .chain(token.contributors.iter().copied())
            .collect(),
        disabled_macros: token.disabled_macros.clone(),
    }
}
fn take_nontrivia(tokens: &mut VecDeque<Token>) -> Option<Token> {
    while tokens.front().is_some_and(Token::is_trivia) {
        tokens.pop_front();
    }
    tokens.pop_front()
}

fn take_line(tokens: &mut VecDeque<Token>) -> Vec<Token> {
    let mut line = Vec::new();
    while tokens.front().is_some_and(|t| t.kind != TokenKind::Newline) {
        line.push(tokens.pop_front().unwrap());
    }
    line
}

fn definition_line(tokens: &mut VecDeque<Token>) -> (Vec<Token>, Vec<Token>) {
    let mut line = Vec::new();
    let mut original = Vec::new();
    while let Some(token) = tokens.front() {
        if token.kind == TokenKind::Newline && !line.last().is_some_and(|t: &Token| t.text == "\\")
        {
            break;
        }
        let token = tokens.pop_front().unwrap();
        original.push(token.clone());
        if token.kind == TokenKind::Newline {
            let slash = line.pop().unwrap();
            let mut newline = token;
            newline.contributors.push(slash.origin);
            line.push(newline);
        } else if token.kind == TokenKind::Comment {
            let continuation = token.text.starts_with("//") && token.text.ends_with('\\');
            line.push(space(&token));
            if continuation {
                let mut slash = token;
                slash.text = "\\".to_owned();
                slash.kind = TokenKind::Symbol;
                line.push(slash);
            }
        } else {
            line.push(token);
        }
    }
    (line, original)
}

// These directives are handled by the parser. They do not change
// preprocessing state or require preprocessing diagnostics.
fn retained_directive(name: &str) -> bool {
    matches!(name, "timescale" | "default_nettype" | "resetall")
}

pub(crate) fn parser_directive(name: &str) -> bool {
    name == "line" || retained_directive(name)
}

fn passthrough(name: &str) -> bool {
    retained_directive(name)
        || matches!(
            name,
            "celldefine"
                | "endcelldefine"
                | "unconnected_drive"
                | "nounconnected_drive"
                | "begin_keywords"
                | "end_keywords"
                | "line"
                | "pragma"
                | "default_decay_time"
                | "default_trireg_strength"
                | "delay_mode_distributed"
                | "delay_mode_path"
                | "delay_mode_unit"
                | "delay_mode_zero"
                | "uselib"
                | "accelerate"
                | "noaccelerate"
                | "expand_vectornets"
                | "noexpand_vectornets"
                | "autoexpand_vectornets"
                | "remove_gatenames"
                | "noremove_gatenames"
                | "remove_netnames"
                | "noremove_netnames"
                | "protect"
                | "endprotect"
                | "protected"
                | "endprotected"
        )
}
fn directive(name: &str) -> bool {
    passthrough(name)
        || matches!(
            name,
            "define"
                | "undef"
                | "undefineall"
                | "include"
                | "ifdef"
                | "ifndef"
                | "elsif"
                | "else"
                | "endif"
        )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod serialization_tests {
    use super::*;

    #[test]
    fn serialized_file_end_comments_cannot_consume_following_tokens() {
        let mut pp = Preprocessor::default();
        let mut source = pp
            .preprocess("// header without final newline", "header.svh")
            .unwrap();
        source.merge(pp.preprocess("module M; endmodule", "caller.sv").unwrap());
        let text = source.text();
        let mut files = SourceMap::default();
        let file = files.add("serialized.sv", text.as_str());
        let tokens = lex(&files, file).unwrap();
        assert_eq!(
            tokens
                .iter()
                .filter(|t| !t.is_trivia())
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>(),
            ["module", "M", ";", "endmodule"],
            "{text}"
        );
    }

    #[test]
    fn text_round_trip_preserves_expansion_token_boundaries() {
        let code = "`define NEG -\n`define POS +\n`define LT <\n`define SLASH /\n`define EMPTY()\n`define NUM() 1\n`define ESC \\escaped\n`define CAT(a,b) a``b\n`NEG-1; `POS+1; `LT<=1; `SLASH*2; `SLASH/*block*/2; `SLASH//line\n2; `NUM().2; `NUM()e+2; `ESC+1; `ESC/*block*/ ; `ESC//line\n; \\literal/*part*/ ; `CAT(foo,bar); 1`EMPTY().2;";
        let mut pp = Preprocessor::default();
        let source = pp.preprocess(code, "tokens.sv").unwrap();
        let text = source.text();
        let mut files = SourceMap::default();
        let file = files.add("serialized.sv", text.as_str());
        let tokens = lex(&files, file).unwrap();
        let significant = |tokens: &[Token]| {
            tokens
                .iter()
                .filter(|t| !t.is_trivia())
                .map(|t| (t.kind, t.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(significant(&tokens), significant(&source.tokens), "{text}");
        assert!(
            text.contains("foobar"),
            "explicit pasting must stay intact: {text}"
        );
    }
}
