use std::{fmt, path::Path};

use crate::nodes::*;
use crate::{Error, IncludePolicy, Options, Preprocessor, SourceMap, Token, TokenKind};

mod assignments;
mod body;
mod checkers;
mod classes;
mod clocking;
mod configurations;
mod constraints;
mod coverage;
#[cfg(test)]
mod coverage_tests;
mod declarations;
mod dpi;
mod expressions;
mod gates;
mod generate;
mod implicit_nets;
mod instances;
mod keywords;
mod lets;
mod modports;
mod nets;
mod non_ansi;
mod numbers;
mod packages;
mod primitives;
mod procedures;
mod properties;
mod setup;
#[cfg(test)]
mod source_tests;
mod subroutines;
#[cfg(test)]
mod tests;
mod times;
mod typedefs;
mod types;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseErrorKind {
    MalformedHeader,
    UnsupportedSyntax,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub diagnostic: Error,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.diagnostic.fmt(f)
    }
}
impl std::error::Error for ParseError {}

/// Owned native declaration syntax, including authored source-item order and
/// compilation-unit variables/nets. Unit headers, DPI prototypes, package
/// imports/exports, typedefs, time declarations and parameter/assign statements
/// and body data/procedural control statements/function/task declarations have grammar nodes
/// in flat native arenas. Opaque body forms preserve their grammar boundaries;
/// semantic consumers must enforce their supported-language contracts.
#[derive(Clone, Debug)]
pub struct Declarations {
    pub sources: SourceMap,
    pub tokens: Vec<Token>,
    pub units: Vec<Unit>,
    pub source_items: Vec<SourceItem>,
    pub expressions: Vec<Expr>,
    pub types: Vec<DataType>,
    pub nested_units: Vec<Unit>,
    pub dpi_declarations: Vec<DpiDeclaration>,
    pub package_bindings: Vec<PackageBinding>,
    pub modport_declarations: Vec<ModportDeclaration>,
    pub assertion_declarations: Vec<AssertionDeclaration>,
    /// Every covergroup declaration (IEEE 1800-2023 19.3), by
    /// [`CovergroupId`].
    pub covergroups: Vec<CovergroupDeclaration>,
    pub clockings: Vec<ClockingDeclaration>,
    /// The select expressions of the cross bins of every covergroup
    /// (19.6.1), by [`SelectId`].
    pub coverage_selects: Vec<SelectExpr>,
    /// Every user-defined nettype declaration, which stays unconverted.
    pub nettypes: Vec<NettypeDeclaration>,
    /// Every `let` declaration, whose item stays unconverted.
    pub lets: Vec<LetDeclaration>,
    pub sequences: Vec<Sequence<CycleDelayBound>>,
    pub type_aliases: Vec<TypeAlias>,
    pub time_declarations: Vec<TimeDeclaration>,
    pub time_directives: Vec<TimeDirective>,
    pub directives: Vec<TokenRange>,
    pub parameter_declarations: Vec<ParameterDeclaration>,
    pub assign_statements: Vec<AssignSyntax>,
    pub data_declarations: Vec<DataDeclaration>,
    pub net_declarations: Vec<NetDeclaration>,
    pub instantiations: Vec<Instantiation>,
    pub body_items: Vec<BodyItem>,
    pub procedures: Vec<Procedure>,
    pub statements: Vec<Statement>,
    pub timing_controls: Vec<TimingControl>,
    pub subroutines: Vec<Subroutine>,
    pub classes: Vec<ClassDeclaration>,
    /// The productions of the `randsequence` statements whose structure
    /// parsed (see [`Randsequence`]).
    pub randsequences: Vec<Randsequence>,
    /// The user-defined primitives the source declares.
    pub primitives: Vec<Primitive>,
    /// Configurations declared at compilation-unit scope (33.4.1).
    pub configurations: Vec<Configuration>,
}

impl Declarations {
    /// Check a compilation unit without expanding checker or assertion
    /// instances. The temporary arenas are never handed to an elaborator.
    pub fn parse_syntax(code: &str, path: &Path) -> Result<()> {
        let (sources, tokens) = Self::input(code, path, crate::lexer::Mode::Source)?;
        Self::from_input(sources, tokens, true).map(drop)
    }

    pub fn parse(code: &str, path: &Path) -> Result<Self> {
        let (sources, tokens) = Self::input(code, path, crate::lexer::Mode::Source)?;
        Self::from_tokens(sources, tokens)
    }

    /// An internal, standalone compilation unit. The analyzer can decline
    /// it before parsing if it has to splice out duplicate definitions.
    #[doc(hidden)]
    pub fn parse_for_execution(
        code: &str,
        path: &Path,
        accept: impl FnOnce(&[Token]) -> bool,
    ) -> Result<Option<Self>> {
        let (sources, tokens) = Self::input(code, path, crate::lexer::Mode::Execution)?;
        if !accept(&tokens) {
            return Ok(None);
        }
        Self::from_tokens(sources, tokens).map(Some)
    }

    /// Private execution arenas may index a contiguous file instead of
    /// owning its spellings. Use `token_slice` throughout analysis, and
    /// `materialize_tokens` before exposing or splicing the owned tokens.
    #[doc(hidden)]
    pub fn parse_indexed(
        code: &str,
        path: &Path,
        accept: impl FnOnce(crate::TokenSlice<'_>) -> bool,
    ) -> Result<Option<Self>> {
        let (sources, tokens) = Self::input(code, path, crate::lexer::Mode::Indexed)?;
        if !accept(crate::TokenSlice::for_input(&sources, &tokens)) {
            return Ok(None);
        }
        Self::from_input(sources, tokens, false).map(Some)
    }

    /// Parse a compilation unit after removing ordered, nonempty,
    /// disjoint ranges of tokens. Only retained declarations must parse. Expanded
    /// inputs keep their original spellings, origins and directive state.
    #[doc(hidden)]
    pub fn parse_indexed_excluding(
        code: &str,
        path: &Path,
        exclude: impl FnOnce(crate::TokenSlice<'_>) -> Vec<std::ops::Range<usize>>,
    ) -> Result<Self> {
        let (mut sources, mut tokens) = Self::input(code, path, crate::lexer::Mode::Indexed)?;
        let input = crate::TokenSlice::for_input(&sources, &tokens);
        let mut dropped = exclude(input);
        if dropped.is_empty() || input.is_empty() {
            return Self::from_input(sources, tokens, false);
        }
        let mut previous = 0;
        for range in &dropped {
            if range.is_empty() || range.start < previous || range.end > input.len() {
                let token = input.at(range.start.min(input.len() - 1));
                return Err(ParseError {
                    kind: ParseErrorKind::MalformedHeader,
                    diagnostic: sources.error(token.origin, "invalid token exclusion range"),
                });
            }
            previous = range.end;
        }
        // A compact input has no macro expansions. After a splice the
        // original file can no longer supply the text between tokens.
        // Translate ranges to bytes before restoring the omitted trivia.
        // Expanded streams already contain all tokens, including trivia.
        let compact = sources.compact_file;
        if let Some(file) = compact {
            for range in &mut dropped {
                *range = input.at(range.start).origin.spelling.start
                    ..input.at(range.end - 1).origin.spelling.end;
            }
            sources.compact_file = None;
            sources.token_spans = Vec::new();
            tokens = crate::lex(&sources, file).map_err(|diagnostic| ParseError {
                kind: ParseErrorKind::MalformedHeader,
                diagnostic,
            })?;
        }
        let mut removed = dropped.into_iter().peekable();
        let mut index = 0;
        tokens.retain(|token| {
            let position = if compact.is_some() {
                token.origin.spelling.start
            } else {
                index
            };
            index += 1;
            while removed.next_if(|r| r.end <= position).is_some() {}
            removed.peek().is_none_or(|r| position < r.start)
        });
        Self::from_tokens(sources, tokens)
    }

    fn input(code: &str, path: &Path, mode: crate::lexer::Mode) -> Result<(SourceMap, Vec<Token>)> {
        let mut pp = Preprocessor::new(Options {
            includes: IncludePolicy::Ignore,
            ..Options::default()
        });
        let tokens = pp
            .parser_input(code, path, mode)
            .map_err(|diagnostic| ParseError {
                kind: ParseErrorKind::MalformedHeader,
                diagnostic,
            })?;
        Ok((pp.sources, tokens))
    }

    pub fn from_tokens(mut sources: SourceMap, tokens: Vec<Token>) -> Result<Self> {
        // A caller supplying a new token sequence owns its positions.
        sources.token_spans = Vec::new();
        Self::from_input(sources, tokens, false)
    }

    fn from_input(sources: SourceMap, mut tokens: Vec<Token>, syntax_only: bool) -> Result<Self> {
        // Neither keyword escaping nor UDP discovery can change which
        // tokens are trivia. Only revisit the stream if their markers occur.
        let mut has_keywords = false;
        let mut has_primitive = false;
        let input = crate::TokenSlice::for_input(&sources, &tokens);
        let mut indices = Vec::with_capacity(input.len());
        let mut lines = Vec::new();
        {
            let mut significant = input.iter().enumerate().filter(|(_, t)| !t.is_trivia());
            while let Some((i, token)) = significant.next() {
                // The preprocessor has already applied each `line mapping.
                // A mapping can occur between any two tokens, including in a
                // multi-line macro actual. Preserve its spelling and directive
                // range without presenting its arguments to the grammar.
                if token.text == "`" && input.get(i + 1).is_some_and(|t| t.text == "line") {
                    let Some((end, _)) = significant.nth(3) else {
                        return Err(ParseError {
                            kind: ParseErrorKind::MalformedHeader,
                            diagnostic: sources
                                .error(token.origin, "incomplete compiler directive"),
                        });
                    };
                    lines.push(TokenRange {
                        start: i,
                        end: end + 1,
                    });
                    continue;
                }
                indices.push(i);
                match token.text {
                    "begin_keywords" => has_keywords = true,
                    "primitive" => has_primitive = true,
                    _ => {}
                }
            }
        }
        if has_keywords {
            keywords::escape_unreserved_keywords(&mut tokens);
        }
        let mut parser = Parser {
            syntax_only,
            expression_jobs: Vec::new(),
            type_jobs: Vec::new(),
            expression_values: Vec::new(),
            sources: &sources,
            tokens: crate::TokenSlice::for_input(&sources, &tokens),
            indices,
            at: 0,
            next_parameter_id: 0,
            inline_constraint_depth: 0,
            sequence_operands: 0,
            in_pattern_constant: false,
            sequence_depth: 0,
            timing_operand_start: None,
            expression_context: ExpressionContext::None,
            source_items: Vec::new(),
            expressions: Vec::new(),
            attribute_values: Vec::new(),
            types: Vec::new(),
            nested_units: Vec::new(),
            dpi_declarations: Vec::new(),
            package_bindings: Vec::new(),
            modport_declarations: Vec::new(),
            assertion_declarations: Vec::new(),
            covergroups: Vec::new(),
            clockings: Vec::new(),
            coverage_selects: Vec::new(),
            nettypes: Vec::new(),
            sequences: Vec::new(),
            type_aliases: Vec::new(),
            time_declarations: Vec::new(),
            time_directives: Vec::new(),
            directives: Vec::new(),
            parameter_declarations: Vec::new(),
            assign_statements: Vec::new(),
            data_declarations: Vec::new(),
            net_declarations: Vec::new(),
            instantiations: Vec::new(),
            body_items: Vec::new(),
            procedures: Vec::new(),
            statements: Vec::new(),
            timing_controls: Vec::new(),
            subroutines: Vec::new(),
            randsequences: Vec::new(),
            class_stack: Vec::new(),
            classes: Vec::new(),
            class_scopes: Vec::new(),
            lets: Vec::new(),
            default_nettype: Some("wire".to_string()),
            unconnected_drive: UnconnectedDrive::None,
            primitive_names: Vec::new(),
            primitives: Vec::new(),
            configurations: Vec::new(),
            checker_headers: Vec::new(),
            checker_edges: fxhash::FxHashMap::default(),
        };
        if has_primitive {
            parser.primitive_names = parser.primitive_names();
        }
        let mut units = parser.units()?;
        if !syntax_only {
            parser.expand_checkers(&mut units)?;
        }
        let source_items = parser.source_items;
        let expressions = parser.expressions;
        let types = parser.types;
        let nested_units = parser.nested_units;
        let dpi_declarations = parser.dpi_declarations;
        let package_bindings = parser.package_bindings;
        let modport_declarations = parser.modport_declarations;
        let assertion_declarations = parser.assertion_declarations;
        let covergroups = parser.covergroups;
        let clockings = parser.clockings;
        let coverage_selects = parser.coverage_selects;
        let nettypes = parser.nettypes;
        let lets = parser.lets;
        let sequences = parser.sequences;
        let type_aliases = parser.type_aliases;
        let time_declarations = parser.time_declarations;
        let time_directives = parser.time_directives;
        let mut directives = parser.directives;
        if !lines.is_empty() {
            directives.extend(lines);
            directives.sort_unstable_by_key(|range| range.start);
        }
        let parameter_declarations = parser.parameter_declarations;
        let assign_statements = parser.assign_statements;
        let data_declarations = parser.data_declarations;
        let net_declarations = parser.net_declarations;
        let instantiations = parser.instantiations;
        let body_items = parser.body_items;
        let procedures = parser.procedures;
        let statements = parser.statements;
        let timing_controls = parser.timing_controls;
        let subroutines = parser.subroutines;
        let classes = parser.classes;
        let randsequences = parser.randsequences;
        let primitives = parser.primitives;
        let configurations = parser.configurations;
        let attribute_values = parser.attribute_values;
        let mut sources = sources;
        sources.attribute_values = attribute_values;
        Ok(Self {
            source_items,
            expressions,
            types,
            nested_units,
            dpi_declarations,
            package_bindings,
            modport_declarations,
            assertion_declarations,
            covergroups,
            clockings,
            coverage_selects,
            nettypes,
            lets,
            sequences,
            type_aliases,
            time_declarations,
            time_directives,
            directives,
            parameter_declarations,
            assign_statements,
            data_declarations,
            net_declarations,
            instantiations,
            body_items,
            procedures,
            statements,
            timing_controls,
            subroutines,
            classes,
            randsequences,
            primitives,
            configurations,
            sources,
            tokens,
            units,
        })
    }

    /// Iterate stable expression handles with their arena nodes in storage order.
    pub fn expression_nodes(&self) -> impl Iterator<Item = (ExprId, &Expr)> {
        self.expressions
            .iter()
            .enumerate()
            .map(|(index, node)| (ExprId(index), node))
    }

    /// Add an expression node, such as one of the analyzer's expansion of a
    /// call, and return its handle.
    pub fn push_expression(&mut self, expression: Expr) -> ExprId {
        self.expressions.push(expression);
        ExprId(self.expressions.len() - 1)
    }

    /// The node of `id`, to rewrite in place.
    pub fn expression_mut(&mut self, id: ExprId) -> &mut Expr {
        &mut self.expressions[id.0]
    }

    /// Add a type node and return its handle.
    pub fn push_data_type(&mut self, data_type: DataType) -> TypeId {
        self.types.push(data_type);
        TypeId(self.types.len() - 1)
    }

    /// Resolve an expression handle without recursive tree traversal.
    pub fn expression(&self, id: ExprId) -> &Expr {
        &self.expressions[id.0]
    }

    /// Resolve a structural datatype handle.
    pub fn type_nodes(&self) -> impl Iterator<Item = (TypeId, &DataType)> {
        self.types
            .iter()
            .enumerate()
            .map(|(index, data)| (TypeId(index), data))
    }

    pub fn data_type(&self, id: TypeId) -> &DataType {
        &self.types[id.0]
    }

    /// Resolve a source-level design-unit handle.
    pub fn source_unit(&self, id: SourceUnitId) -> &Unit {
        &self.units[id.0]
    }

    /// Resolve a nested-unit handle.
    pub fn unit(&self, id: UnitId) -> &Unit {
        &self.nested_units[id.0]
    }

    pub fn dpi_declaration(&self, id: DpiId) -> &DpiDeclaration {
        &self.dpi_declarations[id.0]
    }

    pub fn package_binding(&self, id: PackageBindingId) -> &PackageBinding {
        &self.package_bindings[id.0]
    }

    pub fn modport_declaration(&self, id: ModportDeclarationId) -> &ModportDeclaration {
        &self.modport_declarations[id.0]
    }

    pub fn assertion_declaration(&self, id: AssertionDeclarationId) -> &AssertionDeclaration {
        &self.assertion_declarations[id.0]
    }

    /// Resolve a clocking declaration handle.
    pub fn clocking(&self, id: ClockingId) -> &ClockingDeclaration {
        &self.clockings[id.0]
    }

    /// Resolve a covergroup declaration handle.
    pub fn covergroup(&self, id: CovergroupId) -> &CovergroupDeclaration {
        &self.covergroups[id.0]
    }

    /// Resolve a select-expression handle of a cross bin.
    pub fn coverage_select(&self, id: SelectId) -> &SelectExpr {
        &self.coverage_selects[id.0]
    }

    pub fn sequence(&self, id: SequenceId) -> &Sequence<CycleDelayBound> {
        &self.sequences[id.0]
    }

    pub fn type_alias(&self, id: TypeAliasId) -> &TypeAlias {
        &self.type_aliases[id.0]
    }

    pub fn time_declaration(&self, id: TimeDeclarationId) -> &TimeDeclaration {
        &self.time_declarations[id.0]
    }

    pub fn parameter_declaration(&self, id: ParameterDeclarationId) -> &ParameterDeclaration {
        &self.parameter_declarations[id.0]
    }

    pub fn assign_statement(&self, id: AssignId) -> &AssignSyntax {
        &self.assign_statements[id.0]
    }

    /// Resolve an authored ordinary-net declaration handle.
    pub fn net_declaration(&self, id: NetDeclarationId) -> &NetDeclaration {
        &self.net_declarations[id.0]
    }

    /// Resolve an authored instantiation, including typedef-shaped declarations.
    pub fn instantiation(&self, id: InstantiationId) -> &Instantiation {
        &self.instantiations[id.0]
    }

    pub fn body_item(&self, id: BodyItemId) -> &BodyItem {
        &self.body_items[id.0]
    }

    pub fn data_declaration(&self, id: DataDeclarationId) -> &DataDeclaration {
        &self.data_declarations[id.0]
    }

    pub fn timing_control(&self, id: TimingControlId) -> &TimingControl {
        &self.timing_controls[id.0]
    }

    pub fn procedure(&self, id: ProcedureId) -> &Procedure {
        &self.procedures[id.0]
    }

    /// The productions of `randsequence` statement `id`, if they parsed.
    pub fn randsequence(&self, id: StatementId) -> Option<&Randsequence> {
        self.randsequences
            .iter()
            .find(|randsequence| randsequence.statement == id)
    }

    pub fn statement(&self, id: StatementId) -> &Statement {
        &self.statements[id.0]
    }

    /// Every subroutine, in declaration order.
    pub fn subroutine_ids(&self) -> impl Iterator<Item = SubroutineId> + use<> {
        (0..self.subroutines.len()).map(SubroutineId)
    }

    pub fn subroutine(&self, id: SubroutineId) -> &Subroutine {
        &self.subroutines[id.0]
    }

    /// The original file when a private execution input uses byte spans
    /// in place of trivia tokens. Its expanded text is identical.
    #[doc(hidden)]
    pub fn contiguous_text(&self) -> Option<&std::sync::Arc<str>> {
        self.sources
            .compact_file
            .map(|id| &self.sources.file(id).text)
    }

    /// Value-expression spans of attribute specifications (5.12), excluding
    /// attribute names and flags without an explicit value.
    pub fn attribute_values(&self) -> &[TokenRange] {
        &self.sources.attribute_values
    }

    /// A borrowed view of the tokens referred to by the syntax arenas.
    #[doc(hidden)]
    pub fn token_slice(&self) -> crate::TokenSlice<'_> {
        crate::TokenSlice::for_input(&self.sources, &self.tokens)
    }

    /// Recover exactly the owned token stream of `parse_for_execution`
    /// on the rare paths that require it for inspection or rewriting.
    #[doc(hidden)]
    pub fn materialize_tokens(&mut self) {
        if !self.sources.token_spans.is_empty() {
            self.tokens = self
                .token_slice()
                .iter()
                .map(crate::TokenView::source_token)
                .collect();
            self.sources.token_spans = Vec::new();
        }
    }

    /// Original expanded token spelling, used for diagnostics rather than
    /// semantic normalization or reparsing.
    pub fn token_text(&self, range: TokenRange) -> String {
        if let Some(text) = self.contiguous_text() {
            let mut tokens = self.token_slice().range(range.range());
            let Some(first) = tokens.next() else {
                return String::new();
            };
            let last = tokens.next_back().unwrap_or(first);
            return text[first.origin.spelling.start..last.origin.spelling.end].to_owned();
        }
        self.tokens[range.range()]
            .iter()
            .map(|t| t.text.as_str())
            .collect()
    }

    /// Declaration order including nested units, with each parent before its children.
    pub fn all_units(&self) -> impl Iterator<Item = &Unit> {
        let mut stack = self
            .source_items
            .iter()
            .rev()
            .filter_map(|item| match item.kind {
                SourceItemKind::Unit(id) => Some(self.source_unit(id)),
                SourceItemKind::Declaration(_) => None,
            })
            .collect::<Vec<_>>();
        std::iter::from_fn(move || {
            let unit = stack.pop()?;
            stack.extend(unit.children.iter().rev().map(|id| self.unit(*id)));
            Some(unit)
        })
    }
}

type Result<T> = std::result::Result<T, ParseError>;

/// The grammar enclosing an expression can change where it ends and
/// what kinds of arguments a call can take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExpressionContext {
    /// An ordinary expression.
    None,
    /// A value of a `trans_range_list` (19.5.2): `[*`, `[->` and `[=` after
    /// it begin the repetition, not a select.
    Transition,
    /// Start of a Boolean sequence term (16.7). Nested instances with
    /// event arguments must be followed by a sequence method.
    Sequence(usize),
    /// A leaf of a `select_expression` (19.6.1.2): `with (` after it filters
    /// the selection, unless it follows an array method.
    Select,
}

struct Parser<'a> {
    /// Checking syntax alone does not produce a tree for analysis.
    syntax_only: bool,
    expression_jobs: Vec<expressions::Job>,
    type_jobs: Vec<types::TypeJob>,
    expression_values: Vec<expressions::Value>,
    sources: &'a SourceMap,
    tokens: crate::TokenSlice<'a>,
    indices: Vec<usize>,
    at: usize,
    next_parameter_id: usize,
    inline_constraint_depth: usize,
    /// The Boolean operands of the property specification being parsed.
    sequence_operands: usize,
    /// A pattern constant is being read: `&&&` ends it, as it separates
    /// predicate clauses and case filters (IEEE 1800-2023 12.6).
    in_pattern_constant: bool,
    /// The groups and clocked subsequences the sequence being parsed is in.
    sequence_depth: usize,
    /// Where the delay value or event name of the timing control being
    /// parsed starts. A parenthesis after it begins the controlled
    /// expression or statement, not call arguments.
    timing_operand_start: Option<usize>,
    /// Where an operand of the covergroup grammar being parsed ends
    /// (A.2.11).
    expression_context: ExpressionContext,
    source_items: Vec<SourceItem>,
    expressions: Vec<Expr>,
    attribute_values: Vec<TokenRange>,
    types: Vec<DataType>,
    nested_units: Vec<Unit>,
    dpi_declarations: Vec<DpiDeclaration>,
    package_bindings: Vec<PackageBinding>,
    modport_declarations: Vec<ModportDeclaration>,
    assertion_declarations: Vec<AssertionDeclaration>,
    covergroups: Vec<CovergroupDeclaration>,
    clockings: Vec<ClockingDeclaration>,
    coverage_selects: Vec<SelectExpr>,
    nettypes: Vec<NettypeDeclaration>,
    sequences: Vec<Sequence<CycleDelayBound>>,
    type_aliases: Vec<TypeAlias>,
    time_declarations: Vec<TimeDeclaration>,
    time_directives: Vec<TimeDirective>,
    directives: Vec<TokenRange>,
    parameter_declarations: Vec<ParameterDeclaration>,
    assign_statements: Vec<AssignSyntax>,
    data_declarations: Vec<DataDeclaration>,
    net_declarations: Vec<NetDeclaration>,
    instantiations: Vec<Instantiation>,
    body_items: Vec<BodyItem>,
    procedures: Vec<Procedure>,
    statements: Vec<Statement>,
    timing_controls: Vec<TimingControl>,
    subroutines: Vec<Subroutine>,
    randsequences: Vec<Randsequence>,
    /// Classes whose `endclass` is still ahead, innermost last.
    class_stack: Vec<ClassDeclaration>,
    classes: Vec<ClassDeclaration>,
    /// The scope each finished class in `classes` was declared in, by
    /// index: its enclosing units and outer classes, for completing
    /// scoped external constraints (18.5.1).
    class_scopes: Vec<constraints::ClassScope>,
    /// The net type of implicit nets (IEEE 1800-2023 22.8), `None` after
    /// `default_nettype none`.
    default_nettype: Option<String>,
    /// The `` `unconnected_drive `` directive currently active (IEEE 1800-2023 22.9).
    unconnected_drive: UnconnectedDrive,
    lets: Vec<LetDeclaration>,
    /// The names of the user-defined primitives the source declares.
    primitive_names: Vec<String>,
    primitives: Vec<Primitive>,
    configurations: Vec<Configuration>,
    checker_headers: Vec<checkers::Header>,
    checker_edges: fxhash::FxHashMap<ExprId, TimingEdge>,
}

impl Parser<'_> {
    fn peek(&self) -> &str {
        self.indices
            .get(self.at)
            .map_or("", |i| self.tokens.at(*i).text)
    }
    fn nth(&self, offset: usize) -> &str {
        self.indices
            .get(self.at + offset)
            .map_or("", |i| self.tokens.at(*i).text)
    }
    fn token(&self) -> Option<crate::TokenView<'_>> {
        self.indices.get(self.at).map(|i| self.tokens.at(*i))
    }
    fn eat(&mut self, text: &str) -> bool {
        if self.peek() == text {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, text: &str) -> Result<()> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.error(format!("expected `{text}`, found `{}`", self.peek())))
        }
    }
    fn range(&self, start: usize) -> TokenRange {
        let first = self
            .indices
            .get(start)
            .copied()
            .unwrap_or(self.tokens.len());
        let end = if self.at > start {
            self.indices[self.at - 1] + 1
        } else {
            first
        };
        TokenRange { start: first, end }
    }
    /// Parse the optional `: name` after the keyword that ends a block or
    /// declaration named `begin`, which shall be that name (IEEE 1800-2023
    /// 9.3.4): a name after the end of an unnamed block differs from it.
    fn end_label(&mut self, begin: Option<&Name>) -> Result<Option<Name>> {
        if !self.eat(":") {
            return Ok(None);
        }
        let label = self.name()?;
        if begin.is_none_or(|begin| begin.value() != label.value()) {
            self.at -= 1;
            let error = self.error(match begin {
                Some(begin) => format!(
                    "end label `{}` differs from the name `{}` of its block",
                    label.value(),
                    begin.value()
                ),
                None => format!("end label `{}` of an unnamed block", label.value()),
            });
            return Err(error);
        }
        Ok(Some(label))
    }
    fn error(&self, message: impl Into<String>) -> ParseError {
        let token = self
            .token()
            .or_else(|| self.tokens.last())
            .expect("parser errors require an input token");
        ParseError {
            kind: ParseErrorKind::MalformedHeader,
            diagnostic: self.sources.error(token.origin, message),
        }
    }
    fn unsupported(&self, message: impl Into<String>) -> ParseError {
        let mut error = self.error(message);
        error.kind = ParseErrorKind::UnsupportedSyntax;
        error
    }
    /// An error at the first token of `tokens`, which precede the cursor.
    fn error_at(&self, tokens: TokenRange, message: impl Into<String>) -> ParseError {
        let token = self
            .tokens
            .get(tokens.start)
            .or_else(|| self.tokens.last())
            .expect("parser errors require an input token");
        ParseError {
            kind: ParseErrorKind::MalformedHeader,
            diagnostic: self.sources.error(token.origin, message),
        }
    }
    fn unsupported_at(&self, tokens: TokenRange, message: impl Into<String>) -> ParseError {
        let mut error = self.error_at(tokens, message);
        error.kind = ParseErrorKind::UnsupportedSyntax;
        error
    }
    fn name(&mut self) -> Result<Name> {
        self.contextual_name(&[])
    }
    fn contextual_name(&mut self, keywords: &[&str]) -> Result<Name> {
        let token = self
            .token()
            .ok_or_else(|| self.error("expected an identifier"))?;
        if !matches!(
            token.kind,
            TokenKind::Identifier | TokenKind::EscapedIdentifier
        ) {
            return Err(self.error("expected an identifier"));
        }
        if self.reserved_identifier(token) && !keywords.contains(&token.text) {
            return Err(self.error("reserved keyword cannot be an identifier"));
        }
        let name = Name {
            spelling: token.text.to_owned(),
            origin: token.origin,
        };
        self.at += 1;
        Ok(name)
    }
    fn attributes(&mut self) -> Result<()> {
        self.expression_machine(expressions::Job::Attributes)?;
        Ok(())
    }
}
