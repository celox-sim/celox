use crate::{Error, FileId, Origin, SourceMap, Span};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Whitespace,
    Newline,
    Comment,
    Identifier,
    /// A word inside macro-quoted text. It participates in formal substitution
    /// but is not a keyword/declaration in the original source.
    MacroQuotedIdentifier,
    EscapedIdentifier,
    SystemIdentifier,
    Number,
    String,
    /// Literal characters in macro-quoted text that are not ordinary language
    /// tokens (for example Unicode). Identifiers remain separate for substitution.
    StringFragment,
    Symbol,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub origin: Origin,
    /// Original contributors to a derived token (paste or stringification).
    /// Empty for a token whose spelling is exactly its original source span.
    pub contributors: Vec<Origin>,
    pub(crate) disabled_macros: DisabledMacros,
}

// Macro expansion disables the same set of spellings in every
// replacement token. Ordinary tokens carry only a null pointer.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct DisabledMacros(Option<std::sync::Arc<Vec<String>>>);
impl DisabledMacros {
    pub(crate) fn with(&self, name: &str) -> Self {
        let mut names = Vec::with_capacity(self.len() + 1);
        names.extend_from_slice(self);
        names.push(name.to_owned());
        Self(Some(std::sync::Arc::new(names)))
    }

    pub(crate) fn append(&mut self, other: &Self) {
        if other.is_empty() {
            return;
        }
        if let Some(names) = &mut self.0 {
            std::sync::Arc::make_mut(names).extend_from_slice(other);
        } else {
            *self = other.clone();
        }
    }
}
impl std::ops::Deref for DisabledMacros {
    type Target = [String];
    fn deref(&self) -> &Self::Target {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}
impl std::fmt::Debug for DisabledMacros {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self[..].fmt(f)
    }
}

impl TokenKind {
    fn is_trivia(self) -> bool {
        matches!(
            self,
            TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
        )
    }
}

/// Spelling and location for the parser and semantic analysis.
/// Replacement state and paste contributors stay on the original token.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenView<'a> {
    pub kind: TokenKind,
    pub text: &'a str,
    pub origin: Origin,
}

impl Token {
    /// Construct a synthetic newline separator token anchored at `origin`.
    pub fn newline(origin: Origin) -> Self {
        Self {
            kind: TokenKind::Newline,
            text: "\n".to_owned(),
            origin,
            contributors: Vec::new(),
            disabled_macros: DisabledMacros::default(),
        }
    }

    fn view(&self) -> TokenView<'_> {
        TokenView {
            kind: self.kind,
            text: &self.text,
            origin: self.origin,
        }
    }

    pub fn is_trivia(&self) -> bool {
        self.kind.is_trivia()
    }

    /// Escaped identifiers retain their spelling in `text`; callers that bind
    /// names use this accessor to remove the leading escape.
    pub fn identifier(&self) -> Option<&str> {
        self.view().identifier()
    }
}

impl<'a> TokenView<'a> {
    pub fn is_trivia(self) -> bool {
        self.kind.is_trivia()
    }

    pub fn identifier(self) -> Option<&'a str> {
        match self.kind {
            TokenKind::Identifier | TokenKind::MacroQuotedIdentifier => Some(self.text),
            TokenKind::EscapedIdentifier => self.text.strip_prefix('\\'),
            _ => None,
        }
    }
}

/// Spans in a single, contiguous source, bounded by the file size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TokenSpan {
    start: u32,
    end: u32,
    kind: TokenKind,
}

impl TokenView<'_> {
    // Only for a direct spelling, never a token produced by expansion.
    pub(crate) fn source_token(self) -> Token {
        debug_assert!(self.origin.expansion.is_none());
        Token {
            kind: self.kind,
            text: self.text.to_owned(),
            origin: self.origin,
            contributors: Vec::new(),
            disabled_macros: Default::default(),
        }
    }
}

#[derive(Clone, Copy)]
enum Storage<'a> {
    Owned(&'a [Token]),
    Indexed {
        file: FileId,
        source: &'a str,
        spans: &'a [TokenSpan],
    },
}

/// Read syntax tokens in their original order without copying their spelling.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TokenSlice<'a>(Storage<'a>);

impl<'a> TokenSlice<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        Self(Storage::Owned(tokens))
    }

    pub(crate) fn for_input(sources: &'a SourceMap, tokens: &'a [Token]) -> Self {
        if let Some(file) = sources.compact_file
            && !sources.token_spans.is_empty()
        {
            debug_assert!(tokens.is_empty());
            Self(Storage::Indexed {
                file,
                source: &sources.file(file).text,
                spans: &sources.token_spans,
            })
        } else {
            Self::new(tokens)
        }
    }

    pub fn len(self) -> usize {
        match self.0 {
            Storage::Owned(tokens) => tokens.len(),
            Storage::Indexed { spans, .. } => spans.len(),
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(self, index: usize) -> Option<TokenView<'a>> {
        match self.0 {
            Storage::Owned(tokens) => tokens.get(index).map(Token::view),
            Storage::Indexed {
                file,
                source,
                spans,
            } => {
                let span = spans.get(index)?;
                let start = span.start as usize;
                let end = span.end as usize;
                Some(TokenView {
                    kind: span.kind,
                    text: &source[start..end],
                    origin: Origin {
                        spelling: Span { file, start, end },
                        expansion: None,
                    },
                })
            }
        }
    }

    pub(crate) fn last(self) -> Option<TokenView<'a>> {
        self.get(self.len().checked_sub(1)?)
    }

    #[inline]
    pub fn at(self, index: usize) -> TokenView<'a> {
        self.get(index).expect("token index in syntax node")
    }

    pub fn iter(
        self,
    ) -> impl DoubleEndedIterator<Item = TokenView<'a>> + ExactSizeIterator + Clone {
        self.range(0..self.len())
    }

    pub fn range(
        self,
        range: std::ops::Range<usize>,
    ) -> impl DoubleEndedIterator<Item = TokenView<'a>> + ExactSizeIterator + Clone {
        assert!(range.start <= range.end && range.end <= self.len());
        range.map(move |i| self.at(i))
    }

    pub fn get_range(
        self,
        range: std::ops::Range<usize>,
    ) -> Option<impl DoubleEndedIterator<Item = TokenView<'a>> + ExactSizeIterator + Clone> {
        (range.start <= range.end && range.end <= self.len()).then(|| self.range(range))
    }
}

/// Lossless tokens. Even inactive preprocessor branches must obey lexical
/// conventions (IEEE 1800-2023 22.6). Preprocessor operators are indivisible
/// tokens so that quotes inside macro text are not mistaken for string literals.
pub fn lex(sources: &SourceMap, file: FileId) -> Result<Vec<Token>, Error> {
    lex_with_context(sources, file, Mode::Source, |_| {}).map(|lexed| lexed.tokens)
}

pub(crate) fn lex_quoted(sources: &SourceMap, file: FileId) -> Result<Vec<Token>, Error> {
    lex_with_context(sources, file, Mode::MacroQuote, |_| {}).map(|lexed| lexed.tokens)
}

/// Record only token boundaries that can start preprocessing syntax.
/// A backtick inside a string, comment or escaped identifier is data.
pub(crate) fn for_parser(
    sources: &mut SourceMap,
    file: FileId,
    mode: Mode,
) -> Result<(Vec<Token>, Vec<usize>), Error> {
    let mut directives = Vec::new();
    let lexed = lex_with_context(sources, file, mode, |at| directives.push(at))?;
    if lexed.compact {
        sources.compact_file = Some(file);
        sources.token_spans = lexed.spans;
    }
    Ok((lexed.tokens, directives))
}

pub(crate) enum Mode {
    Source,
    MacroQuote,
    Execution,
    Indexed,
}

struct Lexed {
    tokens: Vec<Token>,
    compact: bool,
    spans: Vec<TokenSpan>,
}

fn lex_with_context(
    sources: &SourceMap,
    file: FileId,
    mode: Mode,
    mut directive: impl FnMut(usize),
) -> Result<Lexed, Error> {
    let source = &sources.file(file).text;
    let macro_quote = matches!(mode, Mode::MacroQuote);
    // Only a contiguous, unexpanded input can recover the text of any
    // token range from the original bytes. Decide before allocating tokens.
    let mut compact = matches!(mode, Mode::Execution | Mode::Indexed) && source.len() >= 32 * 1024;
    let mut omitted = 0;
    let mut tick = false;
    let mut on_directive = false;
    // Keep directive arguments and terminators for line remapping and
    // diagnostics. The last physical token also anchors errors at EOF.
    let omit = |kind: TokenKind, start, end, on_directive: bool| {
        !on_directive && start > 0 && end < source.len() && kind.is_trivia()
    };
    // Size the token buffer exactly for large sources. Keep the scan's
    // boundaries and kinds instead of recognizing every token twice. A
    // token always has nonzero length, so zero can refer to a long token.
    let mut spans = Vec::new();
    let mut long = Vec::new();
    let capacity = if compact || (!macro_quote && source.len() >= 256 * 1024) {
        spans.reserve((source.len() / 4).min(1 << 20));
        scan(sources, file, false, |kind, start, end| {
            if compact {
                let word = &source[start..end];
                // A bind can move tokens to a different position. An
                // expansion or keyword directive can change their spelling.
                if (tick && !crate::preprocess::parser_directive(word))
                    || matches!(word, "bind" | "begin_keywords")
                {
                    compact = false;
                }
                tick = source.as_bytes()[start] == b'`';
                if tick {
                    compact &= word == "`";
                    on_directive = true;
                }
                omitted += usize::from(omit(kind, start, end, on_directive));
                if kind == TokenKind::Newline {
                    on_directive = false;
                }
            }
            let len = end - start;
            let short = u8::try_from(len).unwrap_or_else(|_| {
                long.push(len);
                0
            });
            spans.push((kind, short));
        })?;
        compact &= !tick && omitted != 0;
        spans.len() - if compact { omitted } else { 0 }
    } else {
        (source.len() / 2).min(16_384)
    };
    // Index only contiguous parser input. The file must fit in the
    // offsets, and none of the following tokens can be rewritten.
    let indexed = compact && matches!(mode, Mode::Indexed) && u32::try_from(source.len()).is_ok();
    let mut tokens = Vec::with_capacity(if indexed { 0 } else { capacity });
    let mut index = Vec::with_capacity(if indexed { capacity } else { 0 });
    on_directive = false;
    let mut emit = |kind, start: usize, at: usize| {
        if source.as_bytes()[start] == b'`' {
            directive(tokens.len() + index.len());
            on_directive = true;
        }
        if compact && omit(kind, start, at, on_directive) {
            return;
        }
        if kind == TokenKind::Newline {
            on_directive = false;
        }
        if indexed {
            index.push(TokenSpan {
                kind,
                start: start as u32,
                end: at as u32,
            });
            return;
        }
        tokens.push(Token {
            kind,
            text: source[start..at].to_owned(),
            origin: Origin {
                spelling: Span {
                    file,
                    start,
                    end: at,
                },
                expansion: None,
            },
            contributors: Vec::new(),
            disabled_macros: Default::default(),
        });
    };
    if spans.is_empty() {
        scan(sources, file, macro_quote, emit)?;
    } else {
        let mut long = long.into_iter();
        let mut start = 0;
        for (kind, short) in spans {
            let len = if short == 0 {
                long.next().expect("recorded long token")
            } else {
                usize::from(short)
            };
            emit(kind, start, start + len);
            start += len;
        }
        debug_assert_eq!(start, source.len());
    }
    debug_assert!(!compact || tokens.len() + index.len() == capacity);
    Ok(Lexed {
        tokens,
        compact,
        spans: index,
    })
}

/// Materialize only directive operands and boundaries for a text-only
/// compilation unit with no replacement macros, includes or line changes.
/// The original scanner checks every byte. Keep the first and last token
/// of each literal run for spacing and comment handling in the renderer.
/// The interior is copied verbatim when active, or contributes only line
/// breaks when inactive. Never expose this representation to the parser.
pub(crate) fn conditional_text(sources: &SourceMap, file: FileId) -> Result<Vec<Token>, Error> {
    let code = &sources.file(file).text;
    let token = |kind, start, end| {
        TokenView {
            kind,
            text: &code[start..end],
            origin: Origin {
                spelling: Span { file, start, end },
                expansion: None,
            },
        }
        .source_token()
    };
    let mut tokens = Vec::new();
    let mut suffix = None;
    let mut middle = None;
    let flush =
        |tokens: &mut Vec<Token>, from: Option<usize>, last: Option<(TokenKind, usize, usize)>| {
            if let Some((kind, start, end)) = last {
                if let Some(from) = from
                    && from < start
                {
                    tokens.push(token(TokenKind::StringFragment, from, start));
                }
                tokens.push(token(kind, start, end));
            }
        };
    let mut operands = 0;
    scan(sources, file, false, |kind, start, end| {
        if &code[start..end] == "`" {
            flush(&mut tokens, middle.take(), suffix.take());
            tokens.push(token(kind, start, end));
            // A directive consumes at most a name and one condition.
            // Keep intervening trivia, including physical line breaks.
            operands = 2;
        } else if operands != 0 {
            operands -= usize::from(!kind.is_trivia());
            tokens.push(token(kind, start, end));
        } else if middle.is_none() {
            tokens.push(token(kind, start, end));
            // Keep the newline following a leading line comment visible
            // to the renderer so it does not insert an extra terminator.
            if kind != TokenKind::Comment || !code[start..end].starts_with("//") {
                middle = Some(end);
            }
        } else {
            suffix = Some((kind, start, end));
        }
    })?;
    flush(&mut tokens, middle, suffix);
    Ok(tokens)
}

/// Check even discarded input with exactly the same lexical rules.
pub(crate) fn check(sources: &SourceMap, file: FileId) -> Result<usize, Error> {
    let mut count = 0;
    scan(sources, file, false, |_, _, _| count += 1)?;
    Ok(count)
}

fn scan(
    sources: &SourceMap,
    file: FileId,
    mut macro_quote: bool,
    mut emit: impl FnMut(TokenKind, usize, usize),
) -> Result<(), Error> {
    let source = &sources.file(file).text;
    let bytes = source.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let kind = match bytes[at] {
            b'\n' => {
                if start == 0 || bytes[start - 1] != b'\\' {
                    macro_quote = false;
                }
                at += 1;
                TokenKind::Newline
            }
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => {
                if start == 0 || bytes[start - 1] != b'\\' {
                    macro_quote = false;
                }
                at += 2;
                TokenKind::Newline
            }
            b' ' | b'\t' | b'\r' | 12 => {
                at += 1;
                while at < bytes.len()
                    && matches!(bytes[at], b' ' | b'\t' | b'\r' | 12)
                    && !(bytes[at] == b'\r' && bytes.get(at + 1) == Some(&b'\n'))
                {
                    at += 1;
                }
                TokenKind::Whitespace
            }
            b'/' if !macro_quote && bytes.get(at + 1) == Some(&b'/') => {
                at += 2;
                while at < bytes.len() && !matches!(bytes[at], b'\r' | b'\n') {
                    at += 1;
                }
                TokenKind::Comment
            }
            b'/' if !macro_quote && bytes.get(at + 1) == Some(&b'*') => {
                at += 2;
                while at + 1 < bytes.len() && &bytes[at..at + 2] != b"*/" {
                    at += 1;
                }
                if at + 1 >= bytes.len() {
                    return Err(error(sources, file, start, "unterminated block comment"));
                }
                at += 2;
                TokenKind::Comment
            }
            b'`' => {
                at += if source[at..].starts_with("`\\`\"") || source[at..].starts_with("`\"\"\"") {
                    4
                } else if source[at..].starts_with("``") || source[at..].starts_with("`\"") {
                    2
                } else {
                    1
                };
                if matches!(&source[start..at], "`\"" | "`\"\"\"") {
                    macro_quote = !macro_quote;
                }
                TokenKind::Symbol
            }
            b'"' => {
                let triple = source[at..].starts_with("\"\"\"");
                at += if triple { 3 } else { 1 };
                loop {
                    if at >= bytes.len() {
                        return Err(error(sources, file, start, "unterminated string literal"));
                    }
                    if triple && source[at..].starts_with("\"\"\"") {
                        at += 3;
                        break;
                    }
                    if !triple && bytes[at] == b'"' {
                        at += 1;
                        break;
                    }
                    if !triple && matches!(bytes[at], b'\r' | b'\n') {
                        return Err(error(sources, file, start, "newline in string literal"));
                    }
                    if bytes[at] == b'\\' {
                        at += 1;
                        if bytes.get(at) == Some(&b'\r') && bytes.get(at + 1) == Some(&b'\n') {
                            at += 2;
                            continue;
                        }
                    }
                    if at < bytes.len() {
                        at += source[at..].chars().next().unwrap().len_utf8();
                    }
                }
                TokenKind::String
            }
            b'\\' if macro_quote || bytes.get(at + 1).is_none_or(|b| b.is_ascii_whitespace()) => {
                at += 1;
                TokenKind::Symbol
            }
            b'\\' => {
                at += 1;
                while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                    if !(33..=126).contains(&bytes[at]) {
                        return Err(error(sources, file, at, "non-ASCII escaped identifier"));
                    }
                    at += 1;
                }
                TokenKind::EscapedIdentifier
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                at += 1;
                while at < bytes.len() && identifier_byte(bytes[at]) {
                    at += 1;
                }
                if bytes[start] == b'$' {
                    TokenKind::SystemIdentifier
                } else if macro_quote {
                    TokenKind::MacroQuotedIdentifier
                } else {
                    TokenKind::Identifier
                }
            }
            b'0'..=b'9' => {
                while bytes
                    .get(at)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
                {
                    at += 1;
                }
                if bytes.get(at) == Some(&b'\'')
                    && bytes.get(at + 1).is_some_and(|b| {
                        matches!(b.to_ascii_lowercase(), b's' | b'b' | b'o' | b'd' | b'h')
                    })
                {
                    at = based_number(bytes, at);
                } else {
                    if bytes.get(at) == Some(&b'.')
                        && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
                    {
                        at += 1;
                        while bytes
                            .get(at)
                            .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
                        {
                            at += 1;
                        }
                    }
                    if bytes.get(at).is_some_and(|b| matches!(b, b'e' | b'E')) {
                        let mut exponent = at + 1;
                        if bytes
                            .get(exponent)
                            .is_some_and(|b| matches!(b, b'+' | b'-'))
                        {
                            exponent += 1;
                        }
                        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
                            at = exponent + 1;
                            while bytes
                                .get(at)
                                .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
                            {
                                at += 1;
                            }
                        }
                    }
                    for unit in ["ms", "us", "ns", "ps", "fs", "s"] {
                        if source[at..].starts_with(unit)
                            && !bytes
                                .get(at + unit.len())
                                .is_some_and(|b| identifier_byte(*b))
                        {
                            at += unit.len();
                            break;
                        }
                    }
                }
                TokenKind::Number
            }
            b'\''
                if bytes.get(at + 1).is_some_and(|b| {
                    matches!(
                        b,
                        b'0' | b'1'
                            | b'x'
                            | b'X'
                            | b'z'
                            | b'Z'
                            | b's'
                            | b'S'
                            | b'b'
                            | b'B'
                            | b'o'
                            | b'O'
                            | b'd'
                            | b'D'
                            | b'h'
                            | b'H'
                    )
                }) =>
            {
                at = if matches!(bytes[at + 1], b'0' | b'1' | b'x' | b'X' | b'z' | b'Z') {
                    at + 2
                } else {
                    based_number(bytes, at)
                };
                TokenKind::Number
            }
            b if b.is_ascii_graphic() => {
                // `+/-` and `+%-` are the absolute and the relative tolerance
                // token (IEEE 1800-2023 11.4.13).
                const OPERATORS: &[&str] = &[
                    "<<<=", ">>>=", "<<<", ">>>", "===", "!==", "==?", "!=?", "<<=", ">>=", "->>",
                    "|->", "|=>", "<->", "&&&", "#-#", "#=#", "+/-", "+%-", "**", "++", "--", "&&",
                    "||", "<=", ">=", "==", "!=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=",
                    "|=", "^=", "::", "+:", "-:", "~&", "~|", "~^", "^~", "->", "=>", "*>", "##",
                    "@@", ":=", ":/", ".*", "(*", "*)",
                ];
                // Most punctuation cannot start a multi-byte operator here.
                // Derive the prefix filter from the longest-match list so a
                // new operator cannot silently be split into two tokens.
                const PREFIXES: [u128; 128] = {
                    let mut prefixes = [0u128; 128];
                    let mut i = 0;
                    while i < OPERATORS.len() {
                        let op = OPERATORS[i].as_bytes();
                        prefixes[op[0] as usize] |= 1u128 << op[1];
                        i += 1;
                    }
                    prefixes
                };
                // In +=> and -=> the polarity operator precedes a single
                // parallel-path operator (IEEE 1800-2023 30.4.2).
                let length = if matches!(b, b'+' | b'-') && source[at + 1..].starts_with("=>") {
                    1
                } else if bytes
                    .get(at + 1)
                    .is_some_and(|&c| c.is_ascii() && PREFIXES[b as usize] & (1u128 << c) != 0)
                {
                    // `:` followed by a comment (`3'b0://`, `x:/*`) is not `:/`.
                    let comment_after_colon = source[at..].starts_with(":/")
                        && matches!(bytes.get(at + 2), Some(b'/' | b'*'));
                    OPERATORS
                        .iter()
                        .filter(|op| !(comment_after_colon && **op == ":/"))
                        .find(|op| op.as_bytes()[0] == b && source[at..].starts_with(**op))
                        .map_or(1, |op| op.len())
                } else {
                    1
                };
                at += length;
                TokenKind::Symbol
            }
            _ if macro_quote => {
                at += source[at..].chars().next().unwrap().len_utf8();
                TokenKind::StringFragment
            }
            _ => {
                return Err(error(
                    sources,
                    file,
                    at,
                    "invalid character outside string or comment",
                ));
            }
        };
        emit(kind, start, at);
    }
    Ok(())
}

fn based_number(bytes: &[u8], apostrophe: usize) -> usize {
    let mut at = apostrophe + 1;
    if bytes.get(at).is_some_and(|b| matches!(b, b's' | b'S')) {
        at += 1;
    }
    if bytes
        .get(at)
        .is_some_and(|b| matches!(b.to_ascii_lowercase(), b'b' | b'o' | b'd' | b'h'))
    {
        at += 1;
    }
    let digits = at;
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    if !bytes
        .get(at)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?'))
    {
        return digits;
    }
    while bytes
        .get(at)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?'))
    {
        at += 1;
    }
    at
}

fn identifier_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$')
}

fn error(sources: &SourceMap, file: FileId, at: usize, message: &str) -> Error {
    sources.error(
        Origin {
            spelling: Span {
                file,
                start: at,
                end: at,
            },
            expansion: None,
        },
        message,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_lexer_retains_long_spans_and_directive_positions() {
        let source = format!(
            "/* {} */\r\n`timescale 1ns/1ps\nmodule {}; wire {}; endmodule\n`resetall\n",
            "λ`".repeat(90_000),
            "a".repeat(255),
            "b".repeat(256)
        );
        let mut sources = SourceMap::default();
        let file = sources.add(std::path::Path::new("large.sv"), source.as_str());
        let (tokens, directives) = for_parser(&mut sources, file, Mode::Source).unwrap();
        let mut i = 0;
        scan(&sources, file, false, |kind, start, end| {
            let token = &tokens[i];
            assert_eq!(token.kind, kind);
            assert_eq!(token.text, source[start..end]);
            assert_eq!(token.origin.spelling, Span { file, start, end });
            i += 1;
        })
        .unwrap();
        assert_eq!(i, tokens.len());
        assert_eq!(
            directives
                .iter()
                .map(|&i| tokens[i + 1].text.as_str())
                .collect::<Vec<_>>(),
            ["timescale", "resetall"]
        );
    }

    #[test]
    fn lossless_tokens_have_original_utf8_byte_locations() {
        let text = "/* λ */\r\nmodule \\module (input bit a); $display(\"λ\"); endmodule";
        let mut sources = SourceMap::default();
        let file = sources.add("original.sv", text);
        let tokens = lex(&sources, file).unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.text.as_str()).collect::<String>(),
            text
        );
        for token in &tokens {
            assert_eq!(sources.text(token.origin.spelling), token.text);
        }
        let escaped = tokens
            .iter()
            .find(|t| t.kind == TokenKind::EscapedIdentifier)
            .unwrap();
        assert_eq!(escaped.identifier(), Some("module"));
        assert_eq!(
            sources
                .file(file)
                .line_column(escaped.origin.spelling.start),
            (2, 8)
        );
    }

    #[test]
    fn operator_prefixes_keep_longest_match_and_skip_unrelated_symbols() {
        let text = "a~^b^~c; d<<<=1; ->>x ->x &&& ** @@ ( * ) (* *) :/ +%- +/ - !";
        let mut sources = SourceMap::default();
        let file = sources.add("operators.sv", text);
        let tokens = lex(&sources, file).unwrap();
        let symbols: Vec<_> = tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Symbol)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(
            symbols,
            [
                "~^", "^~", ";", "<<<=", ";", "->>", "->", "&&&", "**", "@@", "(", "*", ")", "(*",
                "*)", ":/", "+%-", "+", "/", "-", "!"
            ]
        );
    }

    #[test]
    fn expanding_one_token_leaves_sibling_recursion_guards_alone() {
        let outer = DisabledMacros::default().with("OUTER");
        let mut left = outer.clone();
        let right = outer.clone();
        left.append(&DisabledMacros::default().with("INNER"));
        assert_eq!(&*left, &["OUTER", "INNER"]);
        assert_eq!(&*right, &["OUTER"]);
        assert_eq!(
            std::mem::size_of::<DisabledMacros>(),
            std::mem::size_of::<usize>()
        );
        assert_eq!(
            std::mem::size_of::<Option<crate::ExpansionId>>(),
            std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn malformed_lexical_constructs_fail() {
        for text in ["/* unterminated", "\"unterminated", "\"line\nbreak\"", "λ"] {
            let mut sources = SourceMap::default();
            let file = sources.add("bad.sv", text);
            assert!(lex(&sources, file).is_err(), "{text}");
        }
    }

    #[test]
    fn colon_before_comment_is_not_dist_weight() {
        let text = "3'b0://c\n3'b1:/*c*/ x :/ 2";
        let mut sources = SourceMap::default();
        let file = sources.add("colon.sv", text);
        let tokens = lex(&sources, file).unwrap();
        let significant = tokens
            .iter()
            .filter(|token| !token.is_trivia())
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(significant, ["3'b0", ":", "3'b1", ":", "x", ":/", "2"]);
    }

    /// The tolerance tokens of IEEE 1800-2023 11.4.13; a `+` before a
    /// comment is not one.
    #[test]
    fn tolerance_operators_are_single_tokens() {
        let text = "[a +/- b] [a+%-b] a+/*c*/-b a +// c\n- b a + / - b";
        let mut sources = SourceMap::default();
        let file = sources.add("tolerance.sv", text);
        let tokens = lex(&sources, file).unwrap();
        let significant = tokens
            .iter()
            .filter(|token| !token.is_trivia())
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            significant,
            [
                "[", "a", "+/-", "b", "]", "[", "a", "+%-", "b", "]", "a", "+", "-", "b", "a", "+",
                "-", "b", "a", "+", "/", "-", "b"
            ]
        );
    }

    #[test]
    fn strings_and_longest_operators_preserve_lexical_boundaries() {
        let text = "\"continued\\\r\nstring\" \"continued\\\nstring\" \"\"\"multi\nline\"\"\" <<<= >>>= |-> |=> ->> <->";
        let mut sources = SourceMap::default();
        let file = sources.add("lexical.sv", text);
        let tokens = lex(&sources, file).unwrap();
        let significant = tokens
            .iter()
            .filter(|token| !token.is_trivia())
            .collect::<Vec<_>>();
        assert!(
            significant[..3]
                .iter()
                .all(|token| token.kind == TokenKind::String)
        );
        assert_eq!(
            significant[3..]
                .iter()
                .map(|token| token.text.as_str())
                .collect::<Vec<_>>(),
            ["<<<=", ">>>=", "|->", "|=>", "->>", "<->"]
        );
    }
}
