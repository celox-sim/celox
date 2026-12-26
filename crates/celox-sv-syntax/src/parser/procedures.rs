use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventContext {
    Control,
    OrderedActual,
    NamedActual,
}

#[derive(Clone)]
struct Header {
    start: usize,
    label: Option<Name>,
    attributes: Option<TokenRange>,
    qualifier: Option<String>,
}

struct CaseState {
    header: Header,
    keyword: String,
    mode: Option<String>,
    expression: Option<ExprId>,
    arms: Vec<CaseArm>,
}
struct ActionState {
    header: Header,
    action: ActionKind,
    allow_else: bool,
}

enum ActionKind {
    Assertion(String, AssertionHeader),
    WaitOrder(Vec<ExprId>),
}

enum Job {
    Parse,
    BlockNext {
        header: Header,
        label: Option<Name>,
        parallel: bool,
        braced: bool,
        items: Vec<StatementId>,
    },
    BlockItem {
        header: Header,
        label: Option<Name>,
        parallel: bool,
        braced: bool,
        items: Vec<StatementId>,
    },
    IfThen {
        header: Header,
        branches: Vec<ConditionalBranch>,
        predicate: Predicate,
    },
    IfNext {
        header: Header,
        branches: Vec<ConditionalBranch>,
    },
    IfElse {
        header: Header,
        branches: Vec<ConditionalBranch>,
    },
    CaseNext(CaseState),
    CaseArm {
        state: CaseState,
        start: usize,
        matches: Vec<CaseMatch>,
        filter: Option<ExprId>,
        default: bool,
    },
    Loop {
        header: Header,
        kind: LoopSyntax,
    },
    DoWhile(Header),
    Timing {
        header: Header,
        control: TimingControlId,
    },
    Wait {
        header: Header,
        condition: ExprId,
    },
    ActionNext(ActionState),
    ActionSuccess(ActionState),
    ActionFailure {
        state: ActionState,
        success: Option<StatementId>,
    },
    /// A `randsequence` statement read up to here, its code blocks `items`
    /// and the positions of the compiler directives among its productions
    /// `directives`.
    RandsequenceNext {
        header: Header,
        items: Vec<StatementId>,
        directives: Vec<usize>,
    },
    RandsequenceBlock {
        header: Header,
        items: Vec<StatementId>,
        directives: Vec<usize>,
    },
}

impl Parser<'_> {
    fn subroutine_call_expression(&self, id: ExprId) -> bool {
        let callable = |id: ExprId| match &self.expressions[id.0].kind {
            ExprKind::Name(name) => !self.reserved_word(&name.spelling),
            ExprKind::Member { .. } => true,
            _ => false,
        };
        match &self.expressions[id.0].kind {
            ExprKind::Call { expression, .. } => callable(*expression),
            ExprKind::ArrayMethodWith { .. } | ExprKind::RandomizeWith { .. } => true,
            _ => callable(id),
        }
    }

    fn call_statement_expression(&self, id: ExprId) -> bool {
        match &self.expressions[id.0].kind {
            ExprKind::Unary { operator, .. } if matches!(operator.as_str(), "++" | "--") => true,
            ExprKind::Cast { target, expression } => {
                matches!(&self.expressions[target.0].kind, ExprKind::Type(id) if matches!(&self.types[id.0].kind, DataTypeKind::Builtin(name) if name == "void"))
                    && self.subroutine_call_expression(*expression)
            }
            _ => self.subroutine_call_expression(id),
        }
    }

    pub(super) fn procedure(&mut self) -> Result<ProcedureId> {
        let start = self.at;
        let kind = match self.peek() {
            "initial" => ProcedureKind::Initial,
            "always" => ProcedureKind::Always,
            "always_comb" => ProcedureKind::AlwaysComb,
            "always_latch" => ProcedureKind::AlwaysLatch,
            "always_ff" => ProcedureKind::AlwaysFf,
            "final" => ProcedureKind::Final,
            _ => return Err(self.error("expected procedural body")),
        };
        self.at += 1;
        let body = self.statement_machine()?;
        let id = ProcedureId(self.procedures.len());
        let authored_statements = self.body_membership(&[body]);
        self.procedures.push(Procedure {
            kind,
            body,
            authored_statements,
            tokens: self.range(start),
        });
        Ok(id)
    }

    /// Identify headers handled by the property parser, including a single
    /// implication at the property level inside optional grouping parentheses.
    /// The cursor is at the `(` of the header; the event expression of its
    /// leading clock may use `or` and `iff`.
    fn boolean_property_header(&self) -> bool {
        let mut depth = 1usize;
        let mut implication = false;
        let mut offset = self.past_clocking_event(1);
        let body_depth = 1 + self.wrapped_implication_depth(offset);
        loop {
            match self.nth(offset) {
                "" => return false,
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        return true;
                    }
                }
                "|->" | "|=>" if depth == body_depth && !implication => implication = true,
                "|->" | "|=>" => return false,
                // The event expression of the clock of a subsequence
                // (16.13) may use `or` and `iff` too.
                "@" => {
                    offset = self.past_clocking_event(offset);
                    continue;
                }
                // A top-level `iff` between Booleans (16.12.8).
                "iff" if depth == body_depth => {}
                word if self.temporal(word, offset) => return false,
                _ => {}
            }
            offset += 1;
        }
    }

    /// A module assertion: deferred immediate checks use `always_comb`, while
    /// clocked concurrent checks wait for their event (IEEE 1800-2023 16.4, 16.14).
    /// A deferred concurrent assertion waits once instances of named
    /// sequences and properties are substituted, at the end of its design
    /// element (`substitute_assertion_instances`).
    pub(super) fn module_assertion(&mut self, defer: bool) -> Result<ProcedureId> {
        let start = self.at;
        let body = self.statement_machine()?;
        let mut kind = ProcedureKind::AlwaysComb;
        if let StatementKind::Assertion {
            header: AssertionHeader::Concurrent { module_item, .. },
            ..
        } = &mut self.statements[body.0].kind
        {
            *module_item = true;
            kind = ProcedureKind::Always;
        }
        let id = ProcedureId(self.procedures.len());
        let authored_statements = self.body_membership(&[body]);
        self.procedures.push(Procedure {
            kind,
            body,
            authored_statements,
            tokens: self.range(start),
        });
        if kind == ProcedureKind::Always && !defer {
            self.wrap_module_assertion(id);
        }
        Ok(id)
    }

    /// Capture syntax ownership before execution graph transformations. This
    /// flat membership also keeps deeply nested scopes independent of Rust's
    /// call stack; opaque statement children remain their own captured scope.
    pub(super) fn body_membership(&self, roots: &[StatementId]) -> Vec<StatementId> {
        let mut pending = roots.to_vec();
        let mut result = Vec::new();
        while let Some(id) = pending.pop() {
            result.push(id);
            let kind = &self.statements[id.0].kind;
            if !matches!(kind, StatementKind::Unconverted { .. }) {
                pending.extend(kind.children());
            }
        }
        result
    }

    fn statement_node(&mut self, header: Header, kind: StatementKind) -> Result<StatementId> {
        let id = StatementId(self.statements.len());
        self.statements.push(Statement {
            label: header.label,
            attributes: header.attributes,
            qualifier: header.qualifier,
            kind,
            tokens: self.range(header.start),
        });
        Ok(id)
    }

    fn statement_header(&mut self) -> Result<Header> {
        while self.directive()? {}
        let start = self.at;
        let label = if self.nth(1) == ":" && !matches!(self.peek(), "begin" | "fork") {
            let name = self.name()?;
            self.expect(":")?;
            Some(name)
        } else {
            None
        };
        let attr_start = self.at;
        self.attributes()?;
        let attributes = (self.at > attr_start).then(|| self.range(attr_start));
        let qualifier = if matches!(self.peek(), "unique" | "unique0" | "priority") {
            let text = self.peek().to_owned();
            self.at += 1;
            Some(text)
        } else {
            None
        };
        Ok(Header {
            start,
            label,
            attributes,
            qualifier,
        })
    }

    fn parentheses(&mut self) -> Result<TokenRange> {
        let start = self.at;
        self.expect("(")?;
        let mut stack = vec![")"];
        while let Some(end) = stack.last().copied() {
            if self.directive()? {
                continue;
            }
            match self.peek() {
                "" => return Err(self.error("unterminated parenthesized syntax")),
                "(" => stack.push(")"),
                "[" => stack.push("]"),
                "{" => stack.push("}"),
                word if word == end => {
                    stack.pop();
                }
                ")" | "]" | "}" => return Err(self.error("mismatched delimiter")),
                _ => {}
            }
            self.at += 1;
        }
        Ok(self.range(start))
    }

    fn semicolon_range(&mut self) -> Result<TokenRange> {
        let start = self.at;
        let mut stack = Vec::new();
        loop {
            if self.directive()? {
                continue;
            }
            match self.peek() {
                "" => return Err(self.error("unterminated statement syntax")),
                ";" if stack.is_empty() => {
                    self.at += 1;
                    return Ok(self.range(start));
                }
                "endmodule" | "endinterface" | "endprogram" | "endfunction" | "endtask"
                | "endcase" | "end"
                    if stack.is_empty() =>
                {
                    return Err(self.error("expected `;` before end of statement scope"));
                }
                "(" => stack.push(")"),
                "[" => stack.push("]"),
                "{" => stack.push("}"),
                word if stack.last().copied() == Some(word) => {
                    stack.pop();
                }
                ")" | "]" | "}" => return Err(self.error("mismatched statement delimiter")),
                _ => {}
            }
            self.at += 1;
        }
    }

    /// A pattern (IEEE 1800-2023 12.6, Syntax 12-4), read where a case
    /// item, an if predicate or a conditional predicate holds one.
    pub(super) fn pattern(&mut self, predicate: bool) -> Result<Pattern> {
        while self.directive()? {}
        let start = self.at;
        if self.eat("(") {
            let inner = self.pattern(false)?;
            self.expect(")")?;
            return match inner {
                Pattern::Constant(inner) => self.constant_pattern(predicate, Some((start, inner))),
                _ => Ok(Pattern::Group(Box::new(inner))),
            };
        }
        if self.eat(".*") {
            return Ok(Pattern::Wildcard);
        }
        if self.eat(".") {
            return Ok(Pattern::Variable(self.name()?));
        }
        if self.eat("tagged") {
            let member = self.name()?;
            // A nested pattern follows unless the pattern ends here: at a
            // case item's `:` or filter, a field's `,` or `}`, or a
            // predicate's `)` or `&&&`.
            let nested = !matches!(self.peek(), ":" | "&&&" | "," | "}" | ")" | ";" | "")
                && !(predicate && self.peek() == "?");
            return Ok(Pattern::Tagged {
                member,
                pattern: nested
                    .then(|| self.pattern(predicate))
                    .transpose()?
                    .map(Box::new),
            });
        }
        if self.eat("'") {
            self.expect("{")?;
            let mut fields = Vec::new();
            if !self.eat("}") {
                loop {
                    // `member : pattern` names its member; a positional
                    // constant that is a lone identifier is followed by
                    // `,` or `}` instead.
                    let named = self.token().is_some_and(|token| {
                        matches!(
                            token.kind,
                            crate::lexer::TokenKind::Identifier
                                | crate::lexer::TokenKind::EscapedIdentifier
                        )
                    }) && self.nth(1) == ":";
                    if named {
                        let name = self.name()?;
                        self.expect(":")?;
                        let pattern = self.pattern(false)?;
                        fields.push(PatternField::Named(name, pattern));
                    } else {
                        fields.push(PatternField::Positional(self.pattern(false)?));
                    }
                    if self.eat("}") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            return Ok(Pattern::Structure(fields));
        }
        self.constant_pattern(predicate, None)
    }

    fn constant_pattern(
        &mut self,
        predicate: bool,
        grouped: Option<(usize, ExprId)>,
    ) -> Result<Pattern> {
        // `&&&` after a constant pattern is the item's filter or the next
        // predicate clause, never part of the constant (12.6).
        let constant = std::mem::replace(&mut self.in_pattern_constant, true);
        // Only a top-level predicate pattern can end at the outer `?:`.
        let minimum = if predicate { 3 } else { 0 };
        let expression = match grouped {
            Some((start, inner)) => self.grouped_expression_tail(start, inner, minimum),
            None => self.expression(minimum),
        };
        self.in_pattern_constant = constant;
        Ok(Pattern::Constant(expression?))
    }

    fn predicate(&mut self) -> Result<Predicate> {
        let start = self.at;
        self.expect("(")?;
        let mut items = Vec::new();
        loop {
            let expression = self.expression(0)?;
            items.push(PredicateItem {
                expression,
                pattern: None,
            });
            if self.eat(")") {
                break;
            }
            self.expect("&&&")?;
        }
        Ok(Predicate {
            items,
            tokens: self.range(start),
        })
    }

    pub(super) fn parenthesized_expression(&mut self) -> Result<ExprId> {
        self.expect("(")?;
        let expression = self.expression(0)?;
        self.expect(")")?;
        Ok(expression)
    }

    fn for_header(&mut self) -> Result<ForHeader> {
        let start = self.at;
        self.expect("(")?;
        let initialization = if self.peek() == ";" {
            None
        } else if self.declaration_start() {
            let mut declarations = Vec::new();
            loop {
                let start = self.at;
                let var = self.eat("var");
                let data_type = self.data_type()?;
                // A for-loop variable declaration names its data type, also
                // after `var` (IEEE 1800-2023 12.7.1, Syntax 12-5).
                if matches!(self.types[data_type.0].kind, DataTypeKind::Implicit) {
                    return Err(self.error("for-loop variable declaration without a data type"));
                }
                let mut variables = Vec::new();
                loop {
                    let start = self.at;
                    let name = self.name()?;
                    self.expect("=")?;
                    let value = self.expression(0)?;
                    variables.push(ForVariable {
                        name,
                        value,
                        tokens: self.range(start),
                    });
                    if !self.eat(",") {
                        break;
                    }
                    if self.declaration_start() {
                        break;
                    }
                }
                declarations.push(ForVariableDeclaration {
                    var,
                    data_type,
                    variables,
                    tokens: self.range(start),
                });
                if self.peek() == ";" {
                    break;
                }
            }
            Some(ForInitialization::Declarations(declarations))
        } else {
            let mut assignments = Vec::new();
            loop {
                let start = self.at;
                let left = self.expression(14)?;
                if !self.variable_lvalue(left) {
                    return Err(self.error("expected for-initializer lvalue"));
                }
                self.expect("=")?;
                let right = self.expression(0)?;
                assignments.push(AssignmentSyntax {
                    left,
                    right,
                    tokens: self.range(start),
                });
                if !self.eat(",") {
                    break;
                }
            }
            Some(ForInitialization::Assignments(assignments))
        };
        self.expect(";")?;
        let condition = if self.peek() == ";" {
            None
        } else {
            Some(self.expression(0)?)
        };
        self.expect(";")?;
        let mut steps = Vec::new();
        if self.peek() != ")" {
            loop {
                let start = self.at;
                let left = self.expression(14)?;
                if matches!(
                    self.peek(),
                    "=" | "+="
                        | "-="
                        | "*="
                        | "/="
                        | "%="
                        | "&="
                        | "|="
                        | "^="
                        | "<<="
                        | ">>="
                        | "<<<="
                        | ">>>="
                ) {
                    if !self.variable_lvalue(left) {
                        return Err(self.error("expected for-step lvalue"));
                    }
                    let operator = self.peek().to_owned();
                    self.at += 1;
                    let right = self.expression(0)?;
                    steps.push(ForStep::Assignment {
                        left,
                        operator,
                        right,
                        tokens: self.range(start),
                    });
                } else {
                    steps.push(ForStep::Expression(left));
                }
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        Ok(ForHeader {
            initialization,
            condition,
            steps,
            tokens: self.range(start),
        })
    }

    pub(super) fn typed_timing_control(&mut self) -> Result<TimingControlId> {
        let start = self.at;
        let kind = match self.peek() {
            "##" => {
                self.at += 1;
                let operand = self.at;
                let parenthesized = self.eat("(");
                let value = if parenthesized {
                    let value = self.expression(0)?;
                    self.expect(")")?;
                    value
                } else if self
                    .token()
                    .is_some_and(|token| token.kind == TokenKind::Number)
                {
                    let mut literal = self.peek().to_owned();
                    self.at += 1;
                    self.finish_numeric_literal(&mut literal)?;
                    if !super::numbers::integral(&literal) {
                        return Err(self.error("expected an integral cycle count"));
                    }
                    self.node(operand, ExprKind::Literal(literal))?
                } else {
                    let name = self.name()?;
                    self.node(operand, ExprKind::Name(name))?
                };
                TimingControlKind::Delay {
                    value,
                    parenthesized,
                }
            }
            "#" => {
                self.at += 1;
                let parenthesized = self.peek() == "(";
                // An unparenthesized delay value is a number, a time literal
                // or a ps_identifier, an identifier with an optional package
                // scope (IEEE 1800-2023 A.2.2.3, A.9.3): in `#Tp (c) ? a : b`
                // or `#p::Tp (c) ? a : b` the parentheses begin the delayed
                // expression, not arguments of a call.
                let identifier = |parser: &Self, offset: usize| {
                    parser
                        .indices
                        .get(parser.at + offset)
                        .map(|index| parser.tokens.at(*index))
                        .is_some_and(|token| {
                            matches!(
                                token.kind,
                                TokenKind::Identifier | TokenKind::EscapedIdentifier
                            )
                        })
                };
                let scoped = (identifier(self, 0) || self.peek() == "$unit")
                    && self.nth(1) == "::"
                    && identifier(self, 2)
                    && self.nth(3) == "(";
                let value =
                    if !parenthesized && (scoped || (identifier(self, 0) && self.nth(1) == "(")) {
                        let name_start = self.at;
                        let first = if self.peek() == "$unit" {
                            let token = self.token().expect("a `$unit` token");
                            let name = Name {
                                spelling: token.text.to_owned(),
                                origin: token.origin,
                            };
                            self.at += 1;
                            name
                        } else {
                            self.name()?
                        };
                        let mut value = self.node(name_start, ExprKind::Name(first))?;
                        if scoped {
                            self.expect("::")?;
                            let name = self.name()?;
                            value = self.node(
                                name_start,
                                ExprKind::Member {
                                    expression: value,
                                    separator: "::".into(),
                                    name,
                                },
                            )?;
                        }
                        value
                    } else {
                        self.delay_operand()?
                    };
                TimingControlKind::Delay {
                    value,
                    parenthesized,
                }
            }
            "@" | "@*" => {
                let star = self.eat("@*");
                if !star {
                    self.expect("@")?;
                }
                let event = if star || self.eat("*") {
                    EventControl::Wildcard
                } else if (self.peek() == "(*" && self.nth(1) == ")")
                    || (self.peek() == "(" && self.nth(1) == "*)")
                {
                    self.at += 2;
                    EventControl::Wildcard
                } else if self.peek() == "(" && self.nth(1) == "*" && self.nth(2) == ")" {
                    self.at += 3;
                    EventControl::Wildcard
                } else if self.eat("(") {
                    EventControl::Items(self.event_items(EventContext::Control)?)
                } else {
                    EventControl::Named(self.timing_operand()?)
                };
                TimingControlKind::Event(event)
            }
            _ => return Err(self.error("expected delay or event control")),
        };
        let id = TimingControlId(self.timing_controls.len());
        self.timing_controls.push(TimingControl {
            kind,
            tokens: self.range(start),
        });
        Ok(id)
    }

    pub(super) fn foreach_header(&mut self) -> Result<ForeachHeader> {
        let start = self.at;
        self.expect("(")?;
        let array_start = self.at;
        let name = if matches!(self.peek(), "$root" | "$unit") {
            let token = self.token().unwrap();
            let name = Name {
                spelling: token.text.to_owned(),
                origin: token.origin,
            };
            self.at += 1;
            name
        } else {
            self.contextual_name(&["this", "super"])?
        };
        let mut array = self.node(array_start, ExprKind::Name(name))?;
        let mut indexed_receiver = false;
        loop {
            match self.peek() {
                "." | "::" => {
                    let separator = self.peek().to_owned();
                    self.at += 1;
                    let name = if separator == "."
                        && matches!(&self.expressions[array.0].kind, ExprKind::Name(name) if name.spelling == "this")
                    {
                        self.contextual_name(&["super"])?
                    } else {
                        self.name()?
                    };
                    array = self.node(
                        array_start,
                        ExprKind::Member {
                            expression: array,
                            separator,
                            name,
                        },
                    )?;
                    indexed_receiver = false;
                }
                "#" => {
                    self.at += 1;
                    let arguments = self
                        .expression_machine(super::expressions::Job::Arguments)?
                        .arguments();
                    array = self.node(
                        array_start,
                        ExprKind::Parameterized {
                            expression: array,
                            arguments,
                        },
                    )?;
                }
                "[" => {
                    let dimension_start = self.at;
                    self.at += 1;
                    let mut slots = Vec::new();
                    loop {
                        slots.push(if matches!(self.peek(), "," | "]") {
                            None
                        } else {
                            Some(self.expression(0)?)
                        });
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect("]")?;
                    if matches!(self.peek(), "." | "[") {
                        let [Some(index)] = slots.as_slice() else {
                            return Err(self.error("expected one hierarchical array index"));
                        };
                        array = self.node(
                            array_start,
                            ExprKind::Select {
                                expression: array,
                                dimension: Box::new(Dimension {
                                    kind: DimensionKind::Index(*index),
                                    tokens: self.range(dimension_start),
                                }),
                            },
                        )?;
                        indexed_receiver = true;
                    } else {
                        if indexed_receiver {
                            return Err(
                                self.error("expected member after hierarchical array indices")
                            );
                        }
                        let variables = slots
                            .into_iter()
                            .map(|slot| match slot {
                                Some(id) => match &self.expressions[id.0].kind {
                                    ExprKind::Name(name)
                                        if !name.spelling.starts_with('$')
                                            && !self.reserved_word(&name.spelling) =>
                                    {
                                        Ok(Some(name.clone()))
                                    }
                                    _ => Err(self.error("expected foreach index variable")),
                                },
                                None => Ok(None),
                            })
                            .collect::<Result<Vec<_>>>()?;
                        if matches!(&self.expressions[array.0].kind, ExprKind::Name(name) if self.reserved_word(&name.spelling))
                        {
                            return Err(self.error("foreach class handle requires a member array"));
                        }
                        self.expect(")")?;
                        return Ok(ForeachHeader {
                            array,
                            variables,
                            tokens: self.range(start),
                        });
                    }
                }
                _ => return Err(self.error("expected foreach array index slots")),
            }
        }
    }

    /// In an ordered actual, an outer comma separates arguments.
    /// A named actual has its own parentheses (A.10, note 36).
    pub(super) fn event_actual(&mut self, named: bool) -> Result<ExprId> {
        let outer = std::mem::replace(&mut self.expression_context, ExpressionContext::None);
        let items = self.event_items(if named {
            EventContext::NamedActual
        } else {
            EventContext::OrderedActual
        });
        self.expression_context = outer;
        // The temporary call node only needs a handle. The caller rejects
        // the completed instance before it can reach execution.
        Ok(items?[0].expression)
    }

    /// Groups use explicit frames and one output vector. Single ordinary
    /// expression groups resume Pratt parsing; event unions never concatenate
    /// nested output vectors or rescan their remaining tokens.
    fn event_items(&mut self, context: EventContext) -> Result<Vec<EventItem>> {
        let mut frames = vec![(self.at - 1, 0usize, false)];
        let mut items: Vec<EventItem> = Vec::new();
        let mut parse = true;
        loop {
            if frames.len() > 1_000_000 {
                return Err(
                    self.unsupported("native event continuation stack exceeds one million entries")
                );
            }
            if parse {
                let start = self.at;
                if self.eat("(") {
                    frames.push((start, items.len(), true));
                    continue;
                }
                let edge = match self.peek() {
                    "posedge" => TimingEdge::Pos,
                    "negedge" => TimingEdge::Neg,
                    "edge" => TimingEdge::Both,
                    _ => TimingEdge::Any,
                };
                if edge != TimingEdge::Any {
                    self.at += 1;
                }
                let expression = self.expression(0)?;
                let iff = if self.eat("iff") {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                items.push(EventItem {
                    edge,
                    expression,
                    iff,
                    tokens: self.range(start),
                });
                parse = false;
            }
            if frames.len() == 1
                && ((context != EventContext::Control && self.peek() == ")")
                    || (context == EventContext::OrderedActual && self.peek() == ","))
            {
                return Ok(items);
            }
            if self.eat("or") || self.eat(",") {
                parse = true;
                continue;
            }
            self.expect(")")?;
            let (start, before, group) = frames.pop().unwrap();
            if group
                && items.len() == before + 1
                && items[before].edge == TimingEdge::Any
                && items[before].iff.is_none()
            {
                let item = items.pop().unwrap();
                let expression = self.grouped_expression_tail(start, item.expression, 0)?;
                let iff = if self.eat("iff") {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                items.push(EventItem {
                    edge: TimingEdge::Any,
                    expression,
                    iff,
                    tokens: self.range(start),
                });
            }
            if frames.is_empty() {
                return Ok(items);
            }
        }
    }

    fn timing_range(&mut self) -> Result<(TokenRange, Option<TimingControlId>, Option<ExprId>)> {
        let start = self.at;
        let mut repeat_count = None;
        let control = match self.peek() {
            "repeat" => {
                self.at += 1;
                self.expect("(")?;
                repeat_count = Some(self.expression(0)?);
                self.expect(")")?;
                if !matches!(self.peek(), "@" | "@*") {
                    return Err(self.error("expected event control after repeat count"));
                }
                Some(self.typed_timing_control()?)
            }
            "#" | "@" | "@*" => Some(self.typed_timing_control()?),
            _ => {
                self.timing_atom()?;
                None
            }
        };
        Ok((self.range(start), control, repeat_count))
    }

    fn timing_atom(&mut self) -> Result<()> {
        let operator = self.peek().to_owned();
        if !matches!(operator.as_str(), "#" | "@" | "@*" | "##") {
            return Err(self.error("expected timing control"));
        }
        self.at += 1;
        if operator == "@*" || (operator == "@" && self.eat("*")) {
            return Ok(());
        }
        // The lexer retains attribute delimiters as longest-match tokens. In
        // an event control the same spelling denotes the wildcard event.
        if operator == "@"
            && ((self.peek() == "(*" && self.nth(1) == ")")
                || (self.peek() == "(" && self.nth(1) == "*)"))
        {
            self.at += 2;
            return Ok(());
        }
        if self.peek() == "(" {
            self.parentheses()?;
        } else {
            self.timing_operand()?;
        }
        Ok(())
    }

    pub(super) fn declaration_start(&self) -> bool {
        if (super::expressions::builtin(self.peek()) && self.nth(1) != "'")
            || matches!(
                self.peek(),
                "const"
                    | "static"
                    | "automatic"
                    | "var"
                    | "signed"
                    | "unsigned"
                    | "struct"
                    | "union"
                    | "enum"
                    | "virtual"
                    | "interface"
                    | "event"
                    | "let"
                    | "nettype"
            )
            || (self.peek() == "type" && self.nth(1) == "(")
        {
            return true;
        }
        self.declaration_name_cursor().is_some()
    }

    pub(super) fn declaration_name_cursor(&self) -> Option<usize> {
        // A keyword names no type, module or interface, such as the `var`
        // of `var type(e) v;` (IEEE 1800-2023 6.23, A.9.3).
        if !self.token().is_some_and(|token| {
            matches!(
                token.kind,
                TokenKind::Identifier | TokenKind::EscapedIdentifier
            ) && !self.reserved_identifier(token)
        }) {
            return None;
        }
        let mut cursor = self.at + 1;
        let word = |at: usize| {
            self.indices
                .get(at)
                .map(|index| self.tokens.at(*index).text)
                .unwrap_or("")
        };
        loop {
            match word(cursor) {
                "::" | "." => {
                    cursor += 2;
                }
                "#" if word(cursor + 1) == "(" => {
                    cursor += 1;
                    let mut depth = 0;
                    loop {
                        match word(cursor) {
                            "" => return None,
                            "(" => depth += 1,
                            ")" => depth -= 1,
                            _ => {}
                        }
                        cursor += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                "[" => {
                    let mut depth = 0;
                    loop {
                        match word(cursor) {
                            "" => return None,
                            "[" => depth += 1,
                            "]" => depth -= 1,
                            _ => {}
                        }
                        cursor += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
        // A parenthesis-free array method followed by `with` is a call,
        // not a declaration whose variable happens to be named `with`.
        if word(cursor) == "with" && matches!(word(cursor + 1), "(" | "{") {
            return None;
        }
        self.indices
            .get(cursor)
            .filter(|index| {
                matches!(
                    self.tokens.at(**index).kind,
                    TokenKind::Identifier | TokenKind::EscapedIdentifier
                )
            })
            .map(|_| cursor)
    }

    fn constructed_declaration(&self) -> bool {
        let mut stack = Vec::new();
        let mut previous = "";
        for index in &self.indices[self.at..] {
            let word = self.tokens.at(*index).text;
            if word == ";" && stack.is_empty() {
                break;
            }
            if word == "new" || (previous == "[" && word == "]") {
                return true;
            }
            match word {
                "(" => stack.push(")"),
                "[" => stack.push("]"),
                "{" => stack.push("}"),
                word if stack.last().copied() == Some(word) => {
                    stack.pop();
                }
                _ => {}
            }
            previous = word;
        }
        false
    }

    fn constructed_initializer(&mut self) -> Result<ExprId> {
        if self.peek() != "new" {
            return self.expression(0);
        }
        let start = self.at;
        let token = self.token().unwrap();
        let name = Name {
            spelling: token.text.to_owned(),
            origin: token.origin,
        };
        self.at += 1;
        if self.peek() == "[" {
            let callee = self.node(start, ExprKind::Name(name))?;
            let dimension_start = self.at;
            self.expect("[")?;
            let size = self.expression(0)?;
            self.expect("]")?;
            let array = self.node(
                start,
                ExprKind::Select {
                    expression: callee,
                    dimension: Box::new(Dimension {
                        kind: DimensionKind::Index(size),
                        tokens: self.range(dimension_start),
                    }),
                },
            )?;
            if self.eat("(") {
                let value = self.expression(0)?;
                self.expect(")")?;
                return self.node(
                    start,
                    ExprKind::Call {
                        expression: array,
                        arguments: vec![Argument {
                            name: None,
                            value: Some(value),
                        }],
                    },
                );
            }
            return Ok(array);
        } else if self.peek() == "(" {
            // A class constructor call keeps its arguments (8.7).
            let callee = self.node(start, ExprKind::Name(name))?;
            let super::expressions::Value::Arguments(arguments) =
                self.expression_machine(super::expressions::Job::Arguments)?
            else {
                return Err(self.error("constructor arguments"));
            };
            return self.node(
                start,
                ExprKind::Call {
                    expression: callee,
                    arguments,
                },
            );
        } else if !matches!(self.peek(), ";" | "," | "") {
            // A shallow copy of an object (8.12).
            let value = self.expression(0)?;
            return self.node(start, ExprKind::Copy(value));
        }
        // The declaration retains its explicit Unconverted semantic owner.
        // This range validates allocation grammar without introducing execution.
        self.node(start, ExprKind::Name(name))
    }

    pub(super) fn local_declaration(&mut self) -> Result<LocalDeclaration> {
        if self.peek() == "let" {
            let start = self.at;
            let tokens = self.semicolon_range()?;
            self.record_let(start)?;
            return Ok(LocalDeclaration::Let(tokens));
        }
        if self.peek() == "nettype" {
            return Ok(LocalDeclaration::Unconverted(self.semicolon_range()?));
        }
        let constructed = self.constructed_declaration();
        let start = self.at;
        let constant = self.eat("const");
        let var = self.eat("var");
        let lifetime = if matches!(self.peek(), "automatic" | "static") {
            let value = self.peek().to_owned();
            self.at += 1;
            Some(value)
        } else {
            None
        };
        let data_type = if self.starts_type() || !var {
            self.data_type()?
        } else {
            self.implicit_type()?
        };
        if !var && matches!(self.types[data_type.0].kind, DataTypeKind::Implicit) {
            return Err(self.error("implicit variable datatype requires `var`"));
        }
        let mut variables = Vec::new();
        loop {
            let start = self.at;
            let name = self.name()?;
            let dimensions = self.dimensions()?;
            let value = if self.eat("=") {
                Some(if constructed {
                    self.constructed_initializer()?
                } else {
                    self.expression(0)?
                })
            } else {
                None
            };
            variables.push(VariableDeclarator {
                name,
                dimensions,
                value,
                tokens: self.range(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        let declaration = VariableDeclaration {
            constant,
            var,
            lifetime,
            data_type,
            variables,
            tokens: self.range(start),
        };
        Ok(if constructed {
            LocalDeclaration::Constructed(declaration)
        } else {
            LocalDeclaration::Variables(declaration)
        })
    }

    fn action_node(
        &mut self,
        state: ActionState,
        success: Option<StatementId>,
        failure: Option<StatementId>,
    ) -> Result<StatementId> {
        let kind = match state.action {
            ActionKind::WaitOrder(events) => StatementKind::WaitOrder {
                events,
                success,
                failure,
            },
            ActionKind::Assertion(keyword, header) => StatementKind::Assertion {
                keyword,
                header,
                success,
                failure,
            },
        };
        self.statement_node(state.header, kind)
    }

    pub(super) fn statement_machine(&mut self) -> Result<StatementId> {
        let mut jobs = vec![Job::Parse];
        let mut values = Vec::new();
        while let Some(job) = jobs.pop() {
            if jobs.len() > 1_000_000 {
                return Err(
                    self.unsupported("native statement continuations exceed one million entries")
                );
            }
            match job {
                Job::Parse => {
                    let header = self.statement_header()?;
                    let word = self.peek().to_owned();
                    match word.as_str() {
                        ";" => {
                            self.at += 1;
                            values.push(self.statement_node(header, StatementKind::Empty)?);
                        }
                        "begin" | "fork" => {
                            self.at += 1;
                            let label = if self.eat(":") {
                                if header.label.is_some() {
                                    return Err(self.error(format!("a block cannot have both a statement label and a name after `{word}` (IEEE 1800-2023 9.3.5)")));
                                }
                                Some(self.name()?)
                            } else {
                                None
                            };
                            jobs.push(Job::BlockNext {
                                header,
                                label,
                                parallel: word == "fork",
                                braced: false,
                                items: Vec::new(),
                            });
                        }
                        "if" => {
                            self.at += 1;
                            let predicate = self.predicate()?;
                            jobs.push(Job::IfThen {
                                header,
                                branches: Vec::new(),
                                predicate,
                            });
                            jobs.push(Job::Parse);
                        }
                        "case" | "casex" | "casez" | "randcase" => {
                            self.at += 1;
                            let expression = if word == "randcase" {
                                None
                            } else {
                                Some(self.parenthesized_expression()?)
                            };
                            let mode = if matches!(self.peek(), "inside" | "matches") {
                                let mode = self.peek().to_owned();
                                self.at += 1;
                                Some(mode)
                            } else {
                                None
                            };
                            jobs.push(Job::CaseNext(CaseState {
                                header,
                                keyword: word,
                                mode,
                                expression,
                                arms: Vec::new(),
                            }));
                        }
                        "for" | "foreach" | "while" | "repeat" | "forever" => {
                            self.at += 1;
                            let kind = match word.as_str() {
                                "for" => LoopSyntax::For(self.for_header()?),
                                "foreach" => LoopSyntax::Foreach(self.foreach_header()?),
                                "while" => LoopSyntax::While(self.parenthesized_expression()?),
                                "repeat" => LoopSyntax::Repeat(self.parenthesized_expression()?),
                                _ => LoopSyntax::Forever,
                            };
                            jobs.push(Job::Loop { header, kind });
                            jobs.push(Job::Parse);
                        }
                        "do" => {
                            self.at += 1;
                            jobs.push(Job::DoWhile(header));
                            jobs.push(Job::Parse);
                        }
                        "#" | "@" | "@*" | "##" => {
                            let control = self.typed_timing_control()?;
                            jobs.push(Job::Timing { header, control });
                            jobs.push(Job::Parse);
                        }
                        "wait" => {
                            self.at += 1;
                            if self.eat("fork") {
                                self.expect(";")?;
                                values.push(self.statement_node(header, StatementKind::WaitFork)?);
                            } else {
                                let condition = self.parenthesized_expression()?;
                                jobs.push(Job::Wait { header, condition });
                                jobs.push(Job::Parse);
                            }
                        }
                        "wait_order" => {
                            self.at += 1;
                            self.expect("(")?;
                            let mut events = Vec::new();
                            loop {
                                let event = self.expression(0)?;
                                let mut part = event;
                                loop {
                                    match &self.expressions[part.0].kind {
                                        ExprKind::Name(name) if !self.reserved_word(&name.spelling) => break,
                                        ExprKind::Member { expression, separator, .. } if separator == "." => part = *expression,
                                        ExprKind::Select { expression, dimension } if part != event && matches!(dimension.kind, DimensionKind::Index(_)) => part = *expression,
                                        _ => return Err(self.error("expected a hierarchical event identifier in wait_order")),
                                    }
                                }
                                events.push(event);
                                if !self.eat(",") {
                                    break;
                                }
                            }
                            self.expect(")")?;
                            jobs.push(Job::ActionNext(ActionState {
                                header,
                                action: ActionKind::WaitOrder(events),
                                allow_else: true,
                            }));
                        }
                        "assert" | "assume" | "cover" | "restrict" | "expect" => {
                            let start = self.at;
                            self.at += 1;
                            let deferred = if self.eat("#") {
                                self.expect("0")?;
                                Some(AssertionDeferral::Zero)
                            } else if self.eat("final") {
                                Some(AssertionDeferral::Final)
                            } else {
                                None
                            };
                            let concurrent = matches!(self.peek(), "property" | "sequence");
                            // `expect ( property_spec ) action_block` (16.17)
                            // has neither a deferral nor `property`.
                            if word == "expect" && (deferred.is_some() || concurrent) {
                                return Err(self.error(
                                    "expect takes `( property_spec )` without `#0`, `final`, `property` or `sequence` (IEEE 1800-2023 16.17)",
                                ));
                            }
                            let property = self.peek() == "property";
                            if concurrent {
                                self.at += 1;
                            }
                            // `expect (property_spec)` (16.17) has no `property`.
                            let typed_property = (property || word == "expect")
                                && self.peek() == "("
                                && self.boolean_property_header();
                            let property_header = if typed_property {
                                self.expect("(")?;
                                let property = self.property_spec(false, Vec::new())?;
                                self.expect(")")?;
                                Some(AssertionHeader::Concurrent {
                                    property,
                                    module_item: false,
                                    tokens: self.range(start),
                                })
                            } else {
                                None
                            };
                            let condition = if !concurrent
                                && matches!(word.as_str(), "assert" | "assume" | "cover")
                            {
                                Some(self.parenthesized_expression()?)
                            } else {
                                if !typed_property {
                                    self.parentheses()?;
                                }
                                None
                            };
                            let tokens = self.range(start);
                            let assertion = match condition {
                                Some(condition) => AssertionHeader::Immediate {
                                    condition,
                                    deferred,
                                    tokens,
                                },
                                None => {
                                    property_header.unwrap_or(AssertionHeader::Unconverted(tokens))
                                }
                            };
                            if word == "restrict" {
                                self.expect(";")?;
                                values.push(self.action_node(
                                    ActionState {
                                        header,
                                        action: ActionKind::Assertion(word, assertion),
                                        allow_else: false,
                                    },
                                    None,
                                    None,
                                )?);
                            } else {
                                let allow_else =
                                    matches!(word.as_str(), "assert" | "assume" | "expect");
                                jobs.push(Job::ActionNext(ActionState {
                                    header,
                                    action: ActionKind::Assertion(word, assertion),
                                    allow_else,
                                }));
                            }
                        }
                        "return" | "break" | "continue" => {
                            self.at += 1;
                            let kind = match word.as_str() {
                                "return" => StatementKind::Return(if self.peek() == ";" {
                                    None
                                } else {
                                    Some(self.expression(0)?)
                                }),
                                "break" => StatementKind::Break,
                                _ => StatementKind::Continue,
                            };
                            self.expect(";")?;
                            values.push(self.statement_node(header, kind)?);
                        }
                        "parameter" | "localparam" => {
                            let id = self.parameter_declaration()?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::Declaration(LocalDeclaration::Parameters(id)),
                            )?);
                        }
                        "typedef" => {
                            let id = self.type_alias()?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::Declaration(LocalDeclaration::TypeAlias(id)),
                            )?);
                        }
                        "import" if self.package_binding_start() => {
                            let id = self.package_binding()?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::Declaration(LocalDeclaration::PackageBinding(id)),
                            )?);
                        }
                        "timeunit" | "timeprecision" => {
                            let id = self.time_declaration()?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::Declaration(LocalDeclaration::Time(id)),
                            )?);
                        }
                        "assign" => {
                            let id = self.assign_statement()?;
                            values.push(
                                self.statement_node(header, StatementKind::ProceduralAssign(id))?,
                            );
                        }
                        "->" | "->>" => {
                            // event_trigger (IEEE 1800-2023 A.6.5)
                            self.at += 1;
                            let nonblocking = word == "->>";
                            let repeat_count = if nonblocking && self.eat("repeat") {
                                let count = self.parenthesized_expression()?;
                                if self.peek() != "@" {
                                    return Err(
                                        self.error("expected an event control after repeat count")
                                    );
                                }
                                Some(count)
                            } else {
                                None
                            };
                            let control = if nonblocking && matches!(self.peek(), "#" | "@" | "@*")
                            {
                                Some(self.typed_timing_control()?)
                            } else {
                                None
                            };
                            let target = self.expression(0)?;
                            self.expect(";")?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::EventTrigger {
                                    nonblocking,
                                    repeat_count,
                                    control,
                                    target,
                                },
                            )?);
                        }
                        "deassign" => {
                            // procedural_continuous_assignment (IEEE
                            // 1800-2023 A.6.2): `deassign variable_lvalue ;`
                            self.at += 1;
                            let target = self.expression(0)?;
                            if !self.variable_lvalue(target) {
                                return Err(self.error("expected deassign lvalue"));
                            }
                            self.expect(";")?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::ProceduralDeassign(target),
                            )?);
                        }
                        "force" => {
                            let id = self.assign_statement_with("force")?;
                            values.push(
                                self.statement_node(header, StatementKind::ProceduralForce(id))?,
                            );
                        }
                        "release" => {
                            // procedural_continuous_assignment (IEEE
                            // 1800-2023 A.6.2): `release variable_lvalue ;`
                            // or `release net_lvalue ;`.
                            self.at += 1;
                            let target = self.expression(0)?;
                            if !self.variable_lvalue(target) {
                                return Err(self.error("expected release lvalue"));
                            }
                            self.expect(";")?;
                            values.push(self.statement_node(
                                header,
                                StatementKind::ProceduralRelease(target),
                            )?);
                        }
                        "disable" => {
                            let tokens = self.semicolon_range()?;
                            values
                                .push(self.statement_node(header, StatementKind::Disable(tokens))?);
                        }
                        "randsequence" => {
                            self.at += 1;
                            if self.peek() == "(" {
                                self.parentheses()?;
                            }
                            jobs.push(Job::RandsequenceNext {
                                header,
                                items: Vec::new(),
                                directives: Vec::new(),
                            });
                        }
                        _ if self.procedural_checker_start() => {
                            if jobs
                                .iter()
                                .any(|job| matches!(job, Job::BlockItem { parallel: true, .. }))
                            {
                                return Err(self.error(
                                    "checker instantiation inside fork-join (IEEE 1800-2023 17.3)",
                                ));
                            }
                            let checker = self.procedural_checker()?;
                            values.push(self.statement_node(header, checker)?);
                        }
                        _ if self.declaration_start() => {
                            let declaration = self.local_declaration()?;
                            values.push(
                                self.statement_node(
                                    header,
                                    StatementKind::Declaration(declaration),
                                )?,
                            );
                        }
                        _ => {
                            let left = self.expression(14)?;
                            if matches!(
                                self.peek(),
                                "=" | "<="
                                    | "+="
                                    | "-="
                                    | "*="
                                    | "/="
                                    | "%="
                                    | "&="
                                    | "|="
                                    | "^="
                                    | "<<="
                                    | ">>="
                                    | "<<<="
                                    | ">>>="
                            ) {
                                if !self.variable_lvalue(left) {
                                    return Err(self.error("expected procedural assignment lvalue"));
                                }
                                let operator = self.peek().to_owned();
                                let nonblocking = operator == "<=";
                                self.at += 1;
                                let (timing, timing_control, repeat_count) =
                                    if matches!(self.peek(), "#" | "@" | "@*" | "repeat" | "##") {
                                        let (tokens, control, repeat_count) =
                                            self.timing_range()?;
                                        (Some(tokens), control, repeat_count)
                                    } else {
                                        (None, None, None)
                                    };
                                let right = self.expression(0)?;
                                self.expect(";")?;
                                values.push(self.statement_node(
                                    header,
                                    StatementKind::Assignment {
                                        left,
                                        operator,
                                        right,
                                        nonblocking,
                                        timing,
                                        timing_control,
                                        repeat_count,
                                    },
                                )?);
                            } else {
                                if !self.call_statement_expression(left) {
                                    return Err(self.error("expected a subroutine call or increment/decrement statement"));
                                }
                                self.expect(";")?;
                                values.push(
                                    self.statement_node(header, StatementKind::Expression(left))?,
                                );
                            }
                        }
                    }
                }
                Job::RandsequenceNext {
                    header,
                    items,
                    mut directives,
                } => loop {
                    let directive = self.at;
                    if self.directive()? {
                        directives.extend(directive..self.at);
                        continue;
                    }
                    match self.peek() {
                        "" => return Err(self.error("unterminated randsequence")),
                        "endsequence" => {
                            self.at += 1;
                            let end = self.at;
                            let start = header.start;
                            let tokens = self.range(header.start);
                            let structure = items.clone();
                            let id = self.statement_node(
                                header,
                                StatementKind::Unconverted {
                                    category: "randsequence".into(),
                                    tokens,
                                    items,
                                },
                            )?;
                            // The productions, read again with the code
                            // blocks parsed already and without the
                            // directives read among them; a form this does
                            // not read leaves the statement opaque.
                            let mut directives = directives.into_iter().peekable();
                            let view = (start..end)
                                .filter(|at| directives.next_if_eq(at).is_none())
                                .map(|at| self.indices[at])
                                .collect::<Vec<_>>();
                            let indices = std::mem::replace(&mut self.indices, view);
                            self.at = 0;
                            let read = self.randsequence_structure(id, &structure);
                            self.indices = indices;
                            self.at = end;
                            if let Some(randsequence) = read? {
                                self.randsequences.push(randsequence);
                            }
                            values.push(id);
                            break;
                        }
                        "(" => {
                            self.parentheses()?;
                        }
                        "{" => {
                            let block = Header {
                                start: self.at,
                                label: None,
                                attributes: None,
                                qualifier: None,
                            };
                            self.at += 1;
                            jobs.push(Job::RandsequenceBlock {
                                header,
                                items,
                                directives,
                            });
                            jobs.push(Job::BlockNext {
                                header: block,
                                label: None,
                                parallel: false,
                                braced: true,
                                items: Vec::new(),
                            });
                            break;
                        }
                        _ => self.at += 1,
                    }
                },
                Job::RandsequenceBlock {
                    header,
                    mut items,
                    directives,
                } => {
                    items.push(values.pop().unwrap());
                    jobs.push(Job::RandsequenceNext {
                        header,
                        items,
                        directives,
                    });
                }
                Job::BlockNext {
                    header,
                    label,
                    parallel,
                    braced,
                    items,
                } => {
                    while self.directive()? {}
                    let end = if braced {
                        self.peek() == "}"
                    } else if parallel {
                        matches!(self.peek(), "join" | "join_any" | "join_none")
                    } else {
                        self.peek() == "end"
                    };
                    if end {
                        let join = self.peek().to_owned();
                        self.at += 1;
                        let end_label = if braced {
                            None
                        } else {
                            self.end_label(label.as_ref().or(header.label.as_ref()))?
                        };
                        let kind = if parallel {
                            StatementKind::Parallel {
                                label,
                                end_label,
                                join,
                                items,
                            }
                        } else {
                            StatementKind::Block {
                                label,
                                end_label,
                                items,
                            }
                        };
                        values.push(self.statement_node(header, kind)?);
                    } else {
                        jobs.push(Job::BlockItem {
                            header,
                            label,
                            parallel,
                            braced,
                            items,
                        });
                        jobs.push(Job::Parse);
                    }
                }
                Job::BlockItem {
                    header,
                    label,
                    parallel,
                    braced,
                    mut items,
                } => {
                    items.push(values.pop().unwrap());
                    jobs.push(Job::BlockNext {
                        header,
                        label,
                        parallel,
                        braced,
                        items,
                    });
                }
                Job::IfThen {
                    header,
                    mut branches,
                    predicate,
                } => {
                    let body = values.pop().unwrap();
                    branches.push(ConditionalBranch { predicate, body });
                    jobs.push(Job::IfNext { header, branches });
                }
                Job::IfNext { header, branches } => {
                    while self.directive()? {}
                    if self.eat("else") {
                        if self.eat("if") {
                            let predicate = self.predicate()?;
                            jobs.push(Job::IfThen {
                                header,
                                branches,
                                predicate,
                            });
                            jobs.push(Job::Parse);
                        } else {
                            jobs.push(Job::IfElse { header, branches });
                            jobs.push(Job::Parse);
                        }
                    } else {
                        values.push(self.statement_node(
                            header,
                            StatementKind::Conditional {
                                branches,
                                otherwise: None,
                            },
                        )?);
                    }
                }
                Job::IfElse { header, branches } => {
                    let otherwise = Some(values.pop().unwrap());
                    values.push(self.statement_node(
                        header,
                        StatementKind::Conditional {
                            branches,
                            otherwise,
                        },
                    )?);
                }
                Job::CaseNext(state) => {
                    while self.directive()? {}
                    if self.eat("endcase") {
                        values.push(self.statement_node(
                            state.header,
                            StatementKind::Case {
                                keyword: state.keyword,
                                mode: state.mode,
                                expression: state.expression,
                                arms: state.arms,
                            },
                        )?);
                    } else {
                        let start = self.at;
                        let default = self.eat("default");
                        let mut matches = Vec::new();
                        let mut filter = None;
                        if default {
                            self.eat(":");
                        } else {
                            loop {
                                if state.mode.as_deref() == Some("matches") {
                                    matches.push(CaseMatch::Pattern(self.pattern(false)?));
                                    if self.eat("&&&") {
                                        filter = Some(self.expression(0)?);
                                    }
                                } else if state.mode.as_deref() == Some("inside")
                                    && self.peek() == "["
                                {
                                    let dimension = self.value_range()?;
                                    let DimensionKind::Range { left, right } = dimension.kind
                                    else {
                                        return Err(self.error("expected inside case range"));
                                    };
                                    matches.push(CaseMatch::Range { left, right });
                                } else {
                                    matches.push(CaseMatch::Expression(self.expression(0)?));
                                }
                                if self.eat(":") {
                                    break;
                                }
                                self.expect(",")?;
                            }
                        }
                        jobs.push(Job::CaseArm {
                            state,
                            start,
                            matches,
                            filter,
                            default,
                        });
                        jobs.push(Job::Parse);
                    }
                }
                Job::CaseArm {
                    mut state,
                    start,
                    matches,
                    filter,
                    default,
                } => {
                    let body = values.pop().unwrap();
                    state.arms.push(CaseArm {
                        matches,
                        default,
                        filter,
                        body,
                        tokens: self.range(start),
                    });
                    jobs.push(Job::CaseNext(state));
                }
                Job::Loop { header, kind } => {
                    let body = values.pop().unwrap();
                    values.push(self.statement_node(header, StatementKind::Loop { kind, body })?);
                }
                Job::DoWhile(header) => {
                    let body = values.pop().unwrap();
                    self.expect("while")?;
                    let expression = self.parenthesized_expression()?;
                    self.expect(";")?;
                    values.push(self.statement_node(
                        header,
                        StatementKind::Loop {
                            kind: LoopSyntax::DoWhile(expression),
                            body,
                        },
                    )?);
                }
                Job::Timing { header, control } => {
                    let body = values.pop().unwrap();
                    values.push(
                        self.statement_node(header, StatementKind::Timing { control, body })?,
                    );
                }
                Job::Wait { header, condition } => {
                    let body = values.pop().unwrap();
                    values.push(
                        self.statement_node(header, StatementKind::Wait { condition, body })?,
                    );
                }
                Job::ActionNext(state) => {
                    if state.allow_else && self.eat("else") {
                        jobs.push(Job::ActionFailure {
                            state,
                            success: None,
                        });
                        jobs.push(Job::Parse);
                    } else {
                        jobs.push(Job::ActionSuccess(state));
                        jobs.push(Job::Parse);
                    }
                }
                Job::ActionSuccess(state) => {
                    let success = Some(values.pop().unwrap());
                    while self.directive()? {}
                    if state.allow_else && self.eat("else") {
                        jobs.push(Job::ActionFailure { state, success });
                        jobs.push(Job::Parse);
                    } else {
                        values.push(self.action_node(state, success, None)?);
                    }
                }
                Job::ActionFailure { state, success } => {
                    let failure = Some(values.pop().unwrap());
                    values.push(self.action_node(state, success, failure)?);
                }
            }
        }
        debug_assert_eq!(values.len(), 1);
        Ok(values.pop().unwrap())
    }
}

impl Parser<'_> {
    /// The productions of `randsequence` statement `id` from its first
    /// token, whose code blocks are `blocks` in order (IEEE 1800-2023
    /// 18.17, A.6.12), or `None` for a form this does not read.
    fn randsequence_structure(
        &mut self,
        id: StatementId,
        blocks: &[StatementId],
    ) -> Result<Option<Randsequence>> {
        let mut blocks = blocks.iter().copied();
        self.expect("randsequence")?;
        self.expect("(")?;
        let main = if self.peek() == ")" {
            None
        } else {
            Some(self.name()?)
        };
        self.expect(")")?;
        let mut productions = Vec::new();
        while self.peek() != "endsequence" {
            let start = self.at;
            // `[data_type_or_void] name [( tf_port_list )] :`: a type comes
            // first unless the name is followed by its formals or the colon
            // (18.17.7).
            let return_type = if matches!(self.nth(1), ":" | "(") {
                None
            } else {
                Some(self.data_type()?)
            };
            let name = self.name()?;
            let formals = if self.peek() == "(" {
                Some(self.subroutine_ports(false)?)
            } else {
                None
            };
            self.expect(":")?;
            let mut rules = Vec::new();
            loop {
                let Some(rule) = self.randsequence_rule(&mut blocks)? else {
                    return Ok(None);
                };
                rules.push(rule);
                if !self.eat("|") {
                    break;
                }
            }
            self.expect(";")?;
            productions.push(RsProduction {
                name,
                return_type,
                formals,
                rules,
                tokens: self.range(start),
            });
        }
        Ok(Some(Randsequence {
            statement: id,
            main,
            productions,
        }))
    }

    /// One `rs_rule`, ending before `|` or `;`.
    fn randsequence_rule(
        &mut self,
        blocks: &mut impl Iterator<Item = StatementId>,
    ) -> Result<Option<RsRule>> {
        let join = if self.peek() == "rand" && self.nth(1) == "join" {
            self.at += 2;
            Some(if self.eat("(") {
                let expression = self.expression(0)?;
                self.expect(")")?;
                Some(expression)
            } else {
                None
            })
        } else {
            None
        };
        let mut items = Vec::new();
        loop {
            match self.peek() {
                "|" | ";" | ":=" => break,
                "" | "endsequence" => return Ok(None),
                "{" => {
                    let Some(code) = self.randsequence_block(blocks) else {
                        return Ok(None);
                    };
                    items.push(RsProd::Code(code));
                }
                "if" => {
                    self.at += 1;
                    self.expect("(")?;
                    let condition = self.expression(0)?;
                    self.expect(")")?;
                    let then = self.expression(14)?;
                    let otherwise = if self.eat("else") {
                        Some(self.expression(14)?)
                    } else {
                        None
                    };
                    items.push(RsProd::If {
                        condition,
                        then,
                        otherwise,
                    });
                }
                "repeat" => {
                    self.at += 1;
                    self.expect("(")?;
                    let count = self.expression(0)?;
                    self.expect(")")?;
                    let item = self.expression(14)?;
                    items.push(RsProd::Repeat { count, item });
                }
                "case" => {
                    self.at += 1;
                    self.expect("(")?;
                    let selector = self.expression(0)?;
                    self.expect(")")?;
                    let mut cases = Vec::new();
                    while !self.eat("endcase") {
                        let mut labels = Vec::new();
                        if self.eat("default") {
                            self.eat(":");
                        } else {
                            loop {
                                labels.push(self.expression(0)?);
                                if !self.eat(",") {
                                    break;
                                }
                            }
                            self.expect(":")?;
                        }
                        let item = self.expression(14)?;
                        self.expect(";")?;
                        cases.push(RsCaseItem { labels, item });
                    }
                    items.push(RsProd::Case {
                        selector,
                        items: cases,
                    });
                }
                _ => items.push(RsProd::Item(self.expression(14)?)),
            }
        }
        // An rs_production_list has at least one rs_prod (A.6.12).
        if items.is_empty() {
            return Err(self.error("a randsequence rule has at least one production"));
        }
        let (weight, weight_code) = if self.eat(":=") {
            let weight = self.randsequence_weight()?;
            let code = if self.peek() == "{" {
                let Some(code) = self.randsequence_block(blocks) else {
                    return Ok(None);
                };
                Some(code)
            } else {
                None
            };
            (Some(weight), code)
        } else {
            (None, None)
        };
        Ok(Some(RsRule {
            join,
            items,
            weight,
            weight_code,
        }))
    }

    /// An `rs_weight_specification`: an integral number, a name with an
    /// optional package scope, or a parenthesized expression (IEEE
    /// 1800-2023 A.6.12).
    fn randsequence_weight(&mut self) -> Result<ExprId> {
        let weight = self.expression(14)?;
        let valid = match &self.expressions[weight.0].kind {
            ExprKind::Literal(value) => super::numbers::integral(value),
            ExprKind::Name(_) | ExprKind::Group(_) => true,
            ExprKind::Member {
                expression,
                separator,
                ..
            } => {
                separator == "::"
                    && matches!(self.expressions[expression.0].kind, ExprKind::Name(_))
            }
            _ => false,
        };
        if !valid {
            return Err(self.error(
                "a randsequence weight is an integral number, a name or a parenthesized expression",
            ));
        }
        Ok(weight)
    }

    /// The code block at `{`, the next of `blocks`, past which it moves.
    fn randsequence_block(
        &mut self,
        blocks: &mut impl Iterator<Item = StatementId>,
    ) -> Option<StatementId> {
        let block = blocks.next()?;
        // A statement's range is in tokens, the parser's position in the
        // tokens it reads.
        let tokens = self.statements[block.0].tokens;
        if self.indices.get(self.at) != Some(&tokens.start) {
            return None;
        }
        while self
            .indices
            .get(self.at)
            .is_some_and(|&token| token < tokens.end)
        {
            self.at += 1;
        }
        Some(block)
    }
}
