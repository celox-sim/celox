use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CallKind {
    Ordinary,
    Parameterized,
    Assertion,
}

// Continuations own syntax handles, never native parser stack frames. The value
// stack has one result per completed job, including list and dimension jobs.
pub(super) enum Job {
    StartType,
    ResumeType,
    Dimensions(Vec<Dimension>),
    DimensionsNext(Vec<Dimension>),
    TypeExpression {
        start: usize,
        minimum: u8,
    },
    Attributes,
    AttributeSpec,
    AttributeValue,
    AttributeNext,
    DropAttributes,
    CallArgumentsAfterAttributes,
    AfterOperatorAttributes {
        precedence: u8,
        right: bool,
        inside: bool,
    },
    Expression(u8),
    ExpressionAfterAttributes {
        start: usize,
        minimum: u8,
    },
    Tail {
        start: usize,
        minimum: u8,
        left: ExprId,
    },
    Unary {
        start: usize,
        minimum: u8,
        operator: String,
    },
    Group {
        start: usize,
        minimum: u8,
    },
    GroupAssignment {
        start: usize,
        minimum: u8,
        left: ExprId,
        operator: String,
    },
    Tagged {
        start: usize,
        minimum: u8,
        member: Name,
    },
    Copy {
        start: usize,
        minimum: u8,
    },
    GroupTypical {
        start: usize,
        minimum: u8,
        first: ExprId,
    },
    GroupMaximum {
        start: usize,
        minimum: u8,
        first: ExprId,
        typical: ExprId,
    },
    Binary {
        start: usize,
        minimum: u8,
        left: ExprId,
        operator: String,
    },
    Then {
        start: usize,
        minimum: u8,
        condition: ExprId,
    },
    Else {
        start: usize,
        minimum: u8,
        condition: ExprId,
        then_expression: ExprId,
    },
    Call {
        start: usize,
        minimum: u8,
        left: ExprId,
        kind: CallKind,
    },
    ArrayMethodWith {
        start: usize,
        minimum: u8,
        left: ExprId,
    },
    Select {
        start: usize,
        minimum: u8,
        left: ExprId,
    },
    Cast {
        start: usize,
        minimum: u8,
        target: ExprId,
    },
    Arguments,
    Argument {
        arguments: Vec<Argument>,
    },
    ArgumentValue {
        arguments: Vec<Argument>,
        name: Option<Name>,
    },
    ArgumentsNext {
        arguments: Vec<Argument>,
    },
    Dimension,
    ValueRange,
    DimensionLeft {
        value_range: bool,
        start: usize,
    },
    DimensionRight {
        value_range: bool,
        start: usize,
        left: ExprId,
        operator: String,
    },
    List {
        end: &'static str,
        stream: bool,
    },
    ListValue {
        end: &'static str,
        stream: bool,
        values: Vec<ExprId>,
    },
    ListNext {
        end: &'static str,
        stream: bool,
        values: Vec<ExprId>,
    },
    StreamRange {
        end: &'static str,
        expression: ExprId,
        values: Vec<ExprId>,
    },
    Concat {
        start: usize,
        minimum: u8,
    },
    ConcatFirst {
        start: usize,
        minimum: u8,
    },
    ConcatValue {
        start: usize,
        minimum: u8,
        values: Vec<ExprId>,
    },
    Replication {
        start: usize,
        minimum: u8,
        count: ExprId,
    },
    StreamSlice {
        start: usize,
        minimum: u8,
        operator: String,
    },
    Stream {
        start: usize,
        minimum: u8,
        operator: String,
        slice: Option<ExprId>,
    },
    Pattern {
        start: usize,
        minimum: u8,
        target: Option<ExprId>,
    },
    PatternFirst {
        start: usize,
        minimum: u8,
        target: Option<ExprId>,
        items: Vec<PatternItem>,
    },
    PatternValue {
        start: usize,
        minimum: u8,
        target: Option<ExprId>,
        items: Vec<PatternItem>,
        key: ExprId,
    },
    PatternReplication {
        start: usize,
        minimum: u8,
        target: Option<ExprId>,
        items: Vec<PatternItem>,
        count: ExprId,
    },
    PatternNext {
        start: usize,
        minimum: u8,
        target: Option<ExprId>,
        items: Vec<PatternItem>,
    },
    Set {
        start: usize,
    },
    SetNext {
        start: usize,
        values: Vec<Dimension>,
    },
    SetValue {
        start: usize,
        values: Vec<Dimension>,
        dimension: bool,
        value_start: usize,
    },
}

pub(super) enum Value {
    Attributes,
    DataType(TypeId),
    Dimensions(Vec<Dimension>),
    Expression(ExprId),
    Arguments(Vec<Argument>),
    Dimension(Dimension),
    List(Vec<ExprId>),
}
impl Value {
    pub(super) fn expression(self) -> ExprId {
        let Self::Expression(value) = self else {
            unreachable!("expression continuation")
        };
        value
    }
    pub(super) fn arguments(self) -> Vec<Argument> {
        let Self::Arguments(value) = self else {
            unreachable!("argument continuation")
        };
        value
    }
    pub(super) fn dimension(self) -> Dimension {
        let Self::Dimension(value) = self else {
            unreachable!("dimension continuation")
        };
        value
    }
    pub(super) fn list(self) -> Vec<ExprId> {
        let Self::List(value) = self else {
            unreachable!("list continuation")
        };
        value
    }
}

impl Parser<'_> {
    /// Whether `left` is a call of `randomize`, or names it.
    fn calls_randomize(&self, left: ExprId) -> bool {
        let callee = match &self.expressions[left.0].kind {
            ExprKind::Call { expression, .. } => *expression,
            _ => left,
        };
        match &self.expressions[callee.0].kind {
            ExprKind::Name(name) | ExprKind::Member { name, .. } => name.value() == "randomize",
            _ => false,
        }
    }

    pub(super) fn variable_lvalue(&self, root: ExprId) -> bool {
        let mut pending = vec![(root, false)];
        while let Some((id, in_scope)) = pending.pop() {
            match &self.expressions[id.0].kind {
                ExprKind::Name(_) => {}
                ExprKind::Member {
                    expression,
                    separator,
                    ..
                } if !in_scope || separator == "::" => {
                    pending.push((*expression, in_scope || separator == "::"));
                }
                ExprKind::Parameterized { expression, .. } if in_scope => {
                    pending.push((*expression, true));
                }
                ExprKind::Select { expression, .. } | ExprKind::StreamSelect { expression, .. }
                    if !in_scope =>
                {
                    pending.push((*expression, false));
                }
                ExprKind::Concatenation(parts) if !in_scope && !parts.is_empty() => {
                    pending.extend(parts.iter().map(|&part| (part, false)));
                }
                ExprKind::Streaming { expressions, .. } if !in_scope && !expressions.is_empty() => {
                    pending.extend(expressions.iter().map(|&expr| (expr, false)));
                }
                ExprKind::Pattern { items, .. } if !in_scope && !items.is_empty() => {
                    pending.extend(items.iter().map(|item| (item.value, false)));
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether `left` is a `.`-member, or a call of one: the shape of an
    /// array method that a `with` clause may follow (7.12).
    fn member_method(&self, left: ExprId) -> bool {
        let callee = match &self.expressions[left.0].kind {
            ExprKind::Call { expression, .. } => *expression,
            _ => left,
        };
        matches!(&self.expressions[callee.0].kind,
            ExprKind::Member { separator, .. } if separator == ".")
    }

    // The terminator belongs to the enclosing construct. A following
    // select, operator, attribute, or continuation of a based literal
    // still needs the expression machine.
    fn delimited_atom(&self) -> Option<ExprKind> {
        if !matches!(self.nth(1), "," | ")" | "]" | "}" | ";" | ":") {
            return None;
        }
        let token = self.token()?;
        match token.kind {
            TokenKind::Number if super::numbers::unsigned(token.text) => {
                Some(ExprKind::Literal(token.text.to_owned()))
            }
            TokenKind::Identifier if !self.reserved_identifier(token) => {
                Some(ExprKind::Name(Name {
                    spelling: token.text.to_owned(),
                    origin: token.origin,
                }))
            }
            _ => None,
        }
    }

    pub(super) fn expression_in(
        &mut self,
        context: ExpressionContext,
        minimum: u8,
    ) -> Result<ExprId> {
        let outer = std::mem::replace(&mut self.expression_context, context);
        let value = self.expression(minimum);
        self.expression_context = outer;
        value
    }

    pub(super) fn expression(&mut self, minimum: u8) -> Result<ExprId> {
        if let Some(kind) = self.delimited_atom() {
            let start = self.at;
            self.at += 1;
            return self.node(start, kind);
        }
        Ok(self
            .expression_machine(Job::Expression(minimum))?
            .expression())
    }
    /// A bare decimal after `#` is an unsigned_number (A.2.2.3). In
    /// `x = #3 'hff` its token ends the delay and the based literal is the RHS.
    pub(super) fn delay_operand(&mut self) -> Result<ExprId> {
        if super::numbers::unsigned(self.peek()) {
            let start = self.at;
            let literal = self.peek().to_owned();
            self.at += 1;
            self.node(start, ExprKind::Literal(literal))
        } else {
            self.timing_operand()
        }
    }

    /// Finish a numeric primary after its first token. Both a scalar
    /// cycle count and a general expression can contain a split size,
    /// base or digit sequence (IEEE 1800-2023 A.8.7).
    fn finish_numeric_literal(&mut self, value: &mut String) -> Result<()> {
        if super::numbers::unsigned(value)
            && self.token().is_some_and(|next| {
                next.kind == TokenKind::Number
                    && next.text.starts_with('\'')
                    && next.text.as_bytes().get(1).is_some_and(|b| {
                        matches!(b.to_ascii_lowercase(), b's' | b'b' | b'o' | b'd' | b'h')
                    })
            })
        {
            value.push_str(self.peek());
            self.at += 1;
        }
        // A macro can supply the digits of a based literal
        // (`5'd`WIDTH`), leaving them in separate tokens; a
        // body such as `0f` lexes as `0` and `f`, adjacent
        // in their spelling.
        if based_without_digits(value) {
            let mut previous: Option<crate::source::Span> = None;
            while let Some(next) = self.token()
                && matches!(next.kind, TokenKind::Number | TokenKind::Identifier)
                && next
                    .text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?'))
                && previous.is_none_or(|span| {
                    span.file == next.origin.spelling.file && span.end == next.origin.spelling.start
                })
            {
                value.push_str(next.text);
                previous = Some(next.origin.spelling);
                self.at += 1;
            }
        }
        if !super::numbers::literal(value) {
            return Err(self.error("invalid numeric literal"));
        }
        // Token spellings keep the whitespace between base and digits.
        value.retain(|character| !character.is_ascii_whitespace());
        Ok(())
    }

    /// A cycle count can have a split size and base, but a synchronous
    /// drive still needs an expression after it (A.6.11). In `##1 'h2a;`
    /// the based literal belongs to the RHS. In `##8 'd2 value;` it is
    /// part of the count. Prefer the complete count if both parses fit.
    pub(super) fn cycle_count_literal(&mut self, drive: bool) -> Result<String> {
        let mut value = self.peek().to_owned();
        self.at += 1;
        let after = self.at;
        let length = value.len();
        let split = drive && super::numbers::unsigned(&value);
        let complete = self.finish_numeric_literal(&mut value);
        let next = self.peek();
        let continues_rhs = matches!(next, ";" | "?" | "[")
            || binding_power(next).is_some()
                && !matches!(next, "+" | "-" | "&" | "|" | "^" | "~^" | "^~");
        if split && self.at != after && (complete.is_err() || continues_rhs) {
            self.at = after;
            value.truncate(length);
        } else {
            complete?;
        }
        if !super::numbers::integral(&value) {
            return Err(self.error("expected an integral cycle count"));
        }
        Ok(value)
    }

    /// The delay value of a delay control, parenthesized or
    /// not, or the event name of an event control, without the
    /// parenthesized expression that may follow it.
    pub(super) fn timing_operand(&mut self) -> Result<ExprId> {
        let outer = self.timing_operand_start.replace(self.at);
        let value = self.expression(14);
        self.timing_operand_start = outer;
        value
    }
    /// Resume an expression after its parenthesized prefix has been parsed.
    pub(super) fn grouped_expression_tail(
        &mut self,
        start: usize,
        inner: ExprId,
        minimum: u8,
    ) -> Result<ExprId> {
        let left = self.node(start, ExprKind::Group(inner))?;
        Ok(self
            .expression_machine(Job::Tail {
                start,
                minimum,
                left,
            })?
            .expression())
    }
    pub(super) fn constant_parameter_expression(&mut self) -> Result<ExprId> {
        let value = self.parameter_expression()?;
        self.validate_constant_operators(value)?;
        Ok(value)
    }

    // Constant operands cannot use assignment/inc-dec expressions. Function
    // call arguments retain their ordinary expression grammar (A.8.2), and
    // type references likewise retain their own expression operand grammar.
    pub(super) fn validate_constant_operators(&self, root: ExprId) -> Result<()> {
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            match &self.expressions[id.0].kind {
                ExprKind::Assignment { .. } => {
                    return Err(self.error("assignment is not a constant-expression operator"));
                }
                ExprKind::Unary {
                    operator,
                    expression,
                    ..
                } => {
                    if matches!(operator.as_str(), "++" | "--") {
                        return Err(self.error(
                            "increment or decrement is not a constant-expression operator",
                        ));
                    }
                    pending.push(*expression);
                }
                ExprKind::Group(value)
                | ExprKind::Copy(value)
                | ExprKind::Member {
                    expression: value, ..
                } => pending.push(*value),
                ExprKind::Binary { left, right, .. } => pending.extend([*left, *right]),
                ExprKind::Conditional {
                    condition,
                    then_expression,
                    else_expression,
                } => pending.extend([*condition, *then_expression, *else_expression]),
                ExprKind::PatternMatch {
                    expression,
                    pattern,
                } => {
                    pending.push(*expression);
                    let mut constants = Vec::new();
                    pattern.constants(&mut constants);
                    pending.extend(constants);
                }
                ExprKind::MinTypMax {
                    minimum,
                    typical,
                    maximum,
                } => pending.extend([*minimum, *typical, *maximum]),
                ExprKind::Cast { target, expression } => pending.extend([*target, *expression]),
                ExprKind::Concatenation(values) => pending.extend(values),
                ExprKind::Replication { count, expressions } => {
                    pending.push(*count);
                    pending.extend(expressions);
                }
                ExprKind::Pattern { target, items } => {
                    pending.extend(target);
                    for item in items {
                        pending.extend(item.key);
                        pending.push(item.value);
                    }
                }
                ExprKind::Select {
                    expression,
                    dimension,
                }
                | ExprKind::StreamSelect {
                    expression,
                    dimension,
                } => {
                    pending.push(*expression);
                    constant_dimension_operands(dimension, &mut pending);
                }
                ExprKind::Set(dimensions) => {
                    for dimension in dimensions {
                        constant_dimension_operands(dimension, &mut pending);
                    }
                }
                ExprKind::Unique(items) => {
                    for item in items {
                        constant_dimension_operands(item, &mut pending);
                    }
                }
                ExprKind::Dist { expression, items } => {
                    pending.push(*expression);
                    for item in items {
                        constant_dimension_operands(&item.value, &mut pending);
                        pending.extend(item.weight.map(|weight| weight.value));
                    }
                }
                ExprKind::Streaming {
                    slice, expressions, ..
                } => {
                    pending.extend(slice);
                    pending.extend(expressions);
                }
                ExprKind::Tagged { value, .. } => pending.extend(value),
                ExprKind::RandomizeWith {
                    expression,
                    constraints,
                    ..
                } => {
                    pending.push(*expression);
                    pending.extend(constraints.iter().flatten());
                }
                ExprKind::ArrayMethodWith {
                    expression,
                    predicate,
                } => {
                    pending.extend([*expression, *predicate]);
                }
                ExprKind::ConstraintForeach { array, body, .. } => {
                    pending.extend([*array, *body]);
                }
                ExprKind::SoftConstraint { expression } => pending.push(*expression),
                ExprKind::DisableSoft {
                    variable,
                    condition,
                } => {
                    pending.push(*variable);
                    pending.extend(*condition);
                }
                ExprKind::SolveBefore { before, after } => {
                    pending.extend(before.iter().chain(after));
                }
                ExprKind::Call { .. }
                | ExprKind::Parameterized { .. }
                | ExprKind::Type(_)
                | ExprKind::Literal(_)
                | ExprKind::Name(_) => {}
            }
        }
        Ok(())
    }

    pub(super) fn parameter_expression(&mut self) -> Result<ExprId> {
        let start = self.at;
        let minimum = self.expression(0)?;
        if !self.eat(":") {
            return Ok(minimum);
        }
        let typical = self.expression(0)?;
        self.expect(":")?;
        let maximum = self.expression(0)?;
        self.node(
            start,
            ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            },
        )
    }
    pub(super) fn dimension(&mut self) -> Result<Dimension> {
        Ok(self.expression_machine(Job::Dimension)?.dimension())
    }
    pub(super) fn value_range(&mut self) -> Result<Dimension> {
        Ok(self.expression_machine(Job::ValueRange)?.dimension())
    }
    pub(super) fn dimensions(&mut self) -> Result<Vec<Dimension>> {
        let mut dimensions = Vec::new();
        while self.peek() == "[" {
            dimensions.push(self.dimension()?);
        }
        self.validate_variable_dimensions(&dimensions)?;
        Ok(dimensions)
    }
    pub(super) fn validate_variable_dimensions(&self, dimensions: &[Dimension]) -> Result<()> {
        for dimension in dimensions {
            match dimension.kind {
                DimensionKind::Indexed { .. } => {
                    return Err(self.error("indexed part-select is not a declaration dimension"));
                }
                DimensionKind::Index(value) | DimensionKind::Queue(Some(value)) => {
                    self.validate_constant_operators(value)?
                }
                DimensionKind::Range { left, right } => {
                    self.validate_constant_operators(left)?;
                    self.validate_constant_operators(right)?;
                }
                DimensionKind::Unsized | DimensionKind::Wildcard | DimensionKind::Queue(None) => {}
            }
        }
        Ok(())
    }

    pub(super) fn validate_unpacked_dimensions(&self, dimensions: &[Dimension]) -> Result<()> {
        self.validate_variable_dimensions(dimensions)?;
        for dimension in dimensions {
            match dimension.kind {
                DimensionKind::Range { .. } => {}
                DimensionKind::Index(value)
                    if !matches!(self.expressions[value.0].kind, ExprKind::Type(_)) => {}
                _ => return Err(self.error("expected an unpacked constant size or range")),
            }
        }
        Ok(())
    }

    pub(super) fn node(&mut self, start: usize, kind: ExprKind) -> Result<ExprId> {
        let id = ExprId(self.expressions.len());
        self.expressions.push(Expr {
            kind,
            tokens: self.range(start),
        });
        Ok(id)
    }
    fn tail(
        &mut self,
        jobs: &mut Vec<Job>,
        start: usize,
        minimum: u8,
        kind: ExprKind,
    ) -> Result<()> {
        let left = self.node(start, kind)?;
        jobs.push(Job::Tail {
            start,
            minimum,
            left,
        });
        Ok(())
    }
    fn operand(start: usize, precedence: u8, right: bool, inside: bool) -> Job {
        if inside {
            Job::Set { start }
        } else {
            Job::Expression(precedence + u8::from(!right))
        }
    }

    /// An edge can start an event_expression in a property_actual_arg
    /// or sequence_actual_arg (16.12, 16.8), including a named argument.
    fn begin_event_argument(&self, caller: Option<&mut Job>) -> bool {
        let ExpressionContext::Sequence(_) = self.expression_context else {
            return false;
        };
        let Some(Job::Call { left, kind, .. }) = caller else {
            return false;
        };
        if *kind == CallKind::Parameterized
            || !matches!(&self.expressions[left.0].kind,
            ExprKind::Name(name) | ExprKind::Member { name, .. } if !name.spelling.starts_with('$'))
        {
            return false;
        }
        let mut offset = 0;
        while self.nth(offset) == "(" {
            offset += 1;
        }
        if !matches!(self.nth(offset), "posedge" | "negedge" | "edge") {
            return false;
        }
        *kind = CallKind::Assertion;
        true
    }

    /// The optional second argument of a value change function is a
    /// clocking event (16.9.3). Preserve its edge separately from the signal.
    fn sampled_event_argument(&mut self, caller: Option<&Job>) -> Result<Option<ExprId>> {
        let Some(Job::Call {
            left,
            kind: CallKind::Ordinary,
            ..
        }) = caller
        else {
            return Ok(None);
        };
        if !matches!(&self.expressions[left.0].kind, ExprKind::Name(name)
            if matches!(name.spelling.as_str(), "$rose" | "$fell" | "$stable" | "$changed"))
        {
            return Ok(None);
        }
        let start = self.at;
        self.expect("@")?;
        if !self.eat("(") || !matches!(self.peek(), "posedge" | "negedge") {
            return Err(self.unsupported("sampled value clock other than a single signal edge"));
        }
        let operator = self.peek().to_string();
        self.at += 1;
        let signal = self.at;
        let name = self.name()?;
        let expression = self.node(signal, ExprKind::Name(name))?;
        if !self.eat(")") {
            return Err(self.unsupported("sampled value clock other than a single signal edge"));
        }
        self.node(
            start,
            ExprKind::Unary {
                operator,
                expression,
                postfix: false,
            },
        )
        .map(Some)
    }

    pub(super) fn expression_machine(&mut self, initial: Job) -> Result<Value> {
        const MAX_JOBS: usize = 1_000_000;
        // Taking the buffers leaves nested parses independent. On an
        // error this invocation drops its unfinished jobs and values.
        let mut jobs = std::mem::take(&mut self.expression_jobs);
        jobs.push(initial);
        let mut type_jobs = std::mem::take(&mut self.type_jobs);
        let mut values = std::mem::take(&mut self.expression_values);
        let mut attribute_value = false;
        while let Some(job) = jobs.pop() {
            if jobs.len() > MAX_JOBS {
                return Err(self
                    .unsupported("native syntax continuation stack exceeds one million entries"));
            }
            // Without an attribute, bypass the empty Attributes and
            // DropAttributes jobs. Near the limit keep the original
            // stack depth check, including both of those jobs.
            let job = match job {
                Job::Expression(minimum) if self.peek() != "(*" && jobs.len() + 2 <= MAX_JOBS => {
                    Job::ExpressionAfterAttributes {
                        start: self.at,
                        minimum,
                    }
                }
                job => job,
            };
            match job {
                Job::StartType | Job::ResumeType => {
                    let step = if matches!(job, Job::StartType) {
                        super::types::TypeJob::Start
                    } else {
                        type_jobs.pop().expect("type continuation")
                    };
                    self.type_job(step, &mut type_jobs, &mut jobs, &mut values)?;
                }
                Job::TypeExpression { start, minimum } => {
                    let Value::DataType(data_type) = values.pop().unwrap() else {
                        unreachable!()
                    };
                    self.tail(&mut jobs, start, minimum, ExprKind::Type(data_type))?;
                }
                Job::Dimensions(mut dimensions) => {
                    if self.peek() == "[" {
                        jobs.push(Job::DimensionsNext(dimensions));
                        jobs.push(Job::Dimension);
                    } else {
                        values.push(Value::Dimensions(std::mem::take(&mut dimensions)));
                    }
                }
                Job::DimensionsNext(mut dimensions) => {
                    dimensions.push(values.pop().unwrap().dimension());
                    jobs.push(Job::Dimensions(dimensions));
                }
                Job::Attributes => {
                    if self.eat("(*") {
                        if attribute_value {
                            return Err(
                                self.error("attribute values cannot contain nested attributes")
                            );
                        }
                        jobs.push(Job::Attributes);
                        jobs.push(Job::AttributeSpec);
                    } else {
                        values.push(Value::Attributes);
                    }
                }
                Job::AttributeSpec => {
                    self.name()?;
                    jobs.push(Job::AttributeNext);
                    if self.eat("=") {
                        attribute_value = true;
                        jobs.push(Job::AttributeValue);
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::AttributeValue => {
                    let expression = values.pop().unwrap().expression();
                    attribute_value = false;
                    self.validate_constant_operators(expression)?;
                    self.attribute_values
                        .push(self.expressions[expression.0].tokens);
                }
                Job::AttributeNext => {
                    if self.eat(",") {
                        jobs.push(Job::AttributeSpec);
                    } else {
                        self.expect("*)")?;
                    }
                }
                Job::DropAttributes => {
                    assert!(matches!(values.pop(), Some(Value::Attributes)));
                }
                Job::AfterOperatorAttributes {
                    precedence,
                    right,
                    inside,
                } => {
                    jobs.push(Self::operand(self.at, precedence, right, inside));
                }
                Job::Expression(minimum) => {
                    jobs.push(Job::ExpressionAfterAttributes {
                        start: self.at,
                        minimum,
                    });
                    jobs.push(Job::DropAttributes);
                    jobs.push(Job::Attributes);
                }
                Job::ExpressionAfterAttributes { start, minimum } => {
                    let word = self.peek();
                    match word {
                        "+" | "-" | "!" | "~" | "&" | "~&" | "|" | "~|" | "^" | "~^" | "^~"
                        | "++" | "--" => {
                            let operator = self.peek().to_owned();
                            self.at += 1;
                            jobs.push(Job::Unary {
                                start,
                                minimum,
                                operator,
                            });
                            jobs.push(Job::Expression(14));
                        }
                        "tagged" => {
                            self.at += 1;
                            let member = self.name()?;
                            if matches!(self.peek(), "" | ";" | "," | ")" | "]" | "}" | ":" | "?") {
                                self.tail(
                                    &mut jobs,
                                    start,
                                    minimum,
                                    ExprKind::Tagged {
                                        member,
                                        value: None,
                                    },
                                )?;
                            } else {
                                jobs.push(Job::Tagged {
                                    start,
                                    minimum,
                                    member,
                                });
                                jobs.push(Job::Expression(0));
                            }
                        }
                        // `new h` copies the object of `h`; `new` followed
                        // by `(`, or by nothing, constructs one (8.7, 8.12).
                        "new"
                            if self.indices.get(self.at + 1).is_some_and(|&index| {
                                let token = self.tokens.at(index);
                                matches!(
                                    token.kind,
                                    TokenKind::Identifier | TokenKind::EscapedIdentifier
                                ) && (!self.reserved_identifier(token)
                                    || matches!(token.text, "this" | "super"))
                            }) =>
                        {
                            self.at += 1;
                            jobs.push(Job::Copy { start, minimum });
                            jobs.push(Job::Expression(0));
                        }
                        "(" => {
                            self.at += 1;
                            jobs.push(Job::Group { start, minimum });
                            jobs.push(Job::Expression(0));
                        }
                        "{" => jobs.push(Job::Concat { start, minimum }),
                        "'" if self.nth(1) == "{" => {
                            self.at += 1;
                            jobs.push(Job::Pattern {
                                start,
                                minimum,
                                target: None,
                            });
                        }
                        word if builtin(word)
                            || matches!(
                                word,
                                "struct" | "union" | "enum" | "virtual" | "interface"
                            )
                            || (word == "type" && self.nth(1) == "(") =>
                        {
                            jobs.push(Job::TypeExpression { start, minimum });
                            jobs.push(Job::StartType);
                        }
                        _ => {
                            let Some(token) = self.token() else {
                                return Err(self.error("expected an expression"));
                            };
                            if self.reserved_identifier(token)
                                && !matches!(
                                    token.text,
                                    "null"
                                        | "default"
                                        | "this"
                                        | "super"
                                        | "new"
                                        | "local"
                                        | "const"
                                        | "signed"
                                        | "unsigned"
                                )
                            {
                                return Err(
                                    self.error("reserved keyword cannot begin an expression")
                                );
                            }
                            let numeric = token.kind == TokenKind::Number;
                            let mut kind = match token.kind {
                                TokenKind::Number | TokenKind::String => {
                                    ExprKind::Literal(token.text.to_owned())
                                }
                                TokenKind::Identifier
                                | TokenKind::EscapedIdentifier
                                | TokenKind::SystemIdentifier => {
                                    if matches!(token.text, "null" | "default") {
                                        ExprKind::Literal(token.text.to_owned())
                                    } else {
                                        ExprKind::Name(Name {
                                            spelling: system_alias(token).to_string(),
                                            origin: token.origin,
                                        })
                                    }
                                }
                                _ => {
                                    return Err(self.unsupported(format!(
                                        "unsupported expression beginning with `{}`",
                                        token.text
                                    )));
                                }
                            };
                            self.at += 1;
                            if numeric && let ExprKind::Literal(value) = &mut kind {
                                self.finish_numeric_literal(value)?;
                            }
                            self.tail(&mut jobs, start, minimum, kind)?;
                        }
                    }
                }
                Job::Tail {
                    start,
                    minimum,
                    left,
                } => match self.peek() {
                    "." | "::" => {
                        let separator = self.peek().to_owned();
                        self.at += 1;
                        let name = if separator == "."
                            && matches!(&self.expressions[left.0].kind, ExprKind::Name(name) if name.spelling == "this")
                        {
                            self.contextual_name(&["and", "or", "xor", "unique", "new", "super"])?
                        } else {
                            self.contextual_name(&["and", "or", "xor", "unique", "new"])?
                        };
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Member {
                                expression: left,
                                separator,
                                name,
                            },
                        )?;
                    }
                    // A user-defined subroutine or method may have attributes
                    // before its optional argument list (A.8.2).
                    "(*" if self.timing_operand_start != Some(start)
                        && matches!(&self.expressions[left.0].kind,
                            ExprKind::Name(name) | ExprKind::Member { name, .. }
                                if !name.spelling.starts_with('$')) =>
                    {
                        jobs.push(Job::Call {
                            start,
                            minimum,
                            left,
                            kind: CallKind::Ordinary,
                        });
                        jobs.push(Job::CallArgumentsAfterAttributes);
                        jobs.push(Job::Attributes);
                    }
                    // A delay value or event name takes no call arguments: in
                    // `#1 (a | b)`, `#(1) (a | b)` and `@e (a | b)` the
                    // parentheses begin the controlled expression (IEEE
                    // 1800-2023 A.6.5, A.2.2.3).
                    "(" | "#"
                        if !(self.peek() == "(" && self.timing_operand_start == Some(start)) =>
                    {
                        let kind = if self.eat("#") {
                            CallKind::Parameterized
                        } else {
                            CallKind::Ordinary
                        };
                        jobs.push(Job::Call {
                            start,
                            minimum,
                            left,
                            kind,
                        });
                        jobs.push(Job::Arguments);
                    }
                    "with"
                        if self.nth(1) == "{"
                            || self.nth(1) == "(" && self.calls_randomize(left) =>
                    {
                        if !self.calls_randomize(left) {
                            return Err(self.error("constraint with block requires randomize"));
                        }
                        self.at += 1;
                        // A restricted constraint block lists the names
                        // that resolve into the object's class (18.7).
                        let restricted = if self.eat("(") {
                            let mut names = Vec::new();
                            if !self.eat(")") {
                                loop {
                                    names.push(self.name()?);
                                    if self.eat(")") {
                                        break;
                                    }
                                    self.expect(",")?;
                                }
                            }
                            if self.peek() != "{" {
                                return Err(self.error("a constraint block after `with (...)`"));
                            }
                            Some(names)
                        } else {
                            None
                        };
                        if self.inline_constraint_depth != 0 {
                            return Err(self.unsupported("inline constraint nesting limit"));
                        }
                        self.inline_constraint_depth += 1;
                        let constraints = self.constraint_block();
                        self.inline_constraint_depth -= 1;
                        let constraints = constraints?;
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::RandomizeWith {
                                expression: left,
                                constraints,
                                restricted,
                            },
                        )?;
                    }
                    // A `with` after a leaf of a select expression filters
                    // the selection (19.6.1.2), unless the leaf is a call of
                    // an array method.
                    "with"
                        if self.nth(1) == "("
                            && self.expression_context == ExpressionContext::Select
                            && !self.member_method(left) =>
                    {
                        values.push(Value::Expression(left));
                    }
                    "with" if self.nth(1) == "(" => {
                        let method = match &self.expressions[left.0].kind {
                            ExprKind::Call {
                                expression,
                                arguments,
                            } => {
                                if arguments.len() > 2
                                    || arguments.iter().any(|argument| {
                                        argument.name.is_some()
                                            || argument.value.is_some_and(|id| {
                                                !matches!(
                                                    &self.expressions[id.0].kind,
                                                    ExprKind::Name(_)
                                                )
                                            })
                                    })
                                {
                                    return Err(self.error(
                                        "array method iterator arguments must be identifiers",
                                    ));
                                }
                                *expression
                            }
                            _ => left,
                        };
                        if !matches!(&self.expressions[method.0].kind,
                            ExprKind::Member { separator, .. } if separator == ".")
                        {
                            return Err(self.error("with expression requires an array method"));
                        }
                        self.at += 1;
                        self.expect("(")?;
                        jobs.push(Job::ArrayMethodWith {
                            start,
                            minimum,
                            left,
                        });
                        jobs.push(Job::Expression(0));
                    }
                    // A transition or sequence repetition (19.5.2, 16.7).
                    "[" if matches!(
                        self.expression_context,
                        ExpressionContext::Transition | ExpressionContext::Sequence(_)
                    ) && matches!(self.nth(1), "*" | "->" | "=") =>
                    {
                        values.push(Value::Expression(left));
                    }
                    "[" => {
                        jobs.push(Job::Select {
                            start,
                            minimum,
                            left,
                        });
                        jobs.push(Job::Dimension);
                    }
                    "'" => {
                        self.at += 1;
                        if self.peek() == "{" {
                            jobs.push(Job::Pattern {
                                start,
                                minimum,
                                target: Some(left),
                            });
                        } else {
                            self.expect("(")?;
                            jobs.push(Job::Cast {
                                start,
                                minimum,
                                target: left,
                            });
                            jobs.push(Job::Expression(0));
                        }
                    }
                    "++" | "--" => {
                        if !self.variable_lvalue(left) {
                            return Err(
                                self.error("increment or decrement requires a variable lvalue")
                            );
                        }
                        let operator = self.peek().to_owned();
                        self.at += 1;
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Unary {
                                operator,
                                expression: left,
                                postfix: true,
                            },
                        )?;
                    }
                    // A conditional predicate clause (12.6.2, 12.6.3):
                    // its clauses join with `&&&`, tighter than `?:`.
                    // `matches` also binds on the right of `&&&`, which
                    // reads its clause at precedence 3.
                    "matches" if minimum <= 3 => {
                        self.at += 1;
                        let pattern = self.pattern(true)?;
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::PatternMatch {
                                expression: left,
                                pattern,
                            },
                        )?;
                    }
                    "&&&" if minimum <= 2 && !self.in_pattern_constant => {
                        self.at += 1;
                        jobs.push(Job::Binary {
                            start,
                            minimum,
                            left,
                            operator: "&&&".to_owned(),
                        });
                        jobs.push(Job::Expression(3));
                    }
                    "?" if minimum <= 2 => {
                        self.at += 1;
                        jobs.push(Job::Then {
                            start,
                            minimum,
                            condition: left,
                        });
                        jobs.push(Job::Expression(0));
                    }
                    operator => {
                        if let Some((precedence, right)) =
                            binding_power(operator).filter(|(power, _)| *power >= minimum)
                        {
                            let operator = operator.to_owned();
                            self.at += 1;
                            let inside = operator == "inside";
                            jobs.push(Job::Binary {
                                start,
                                minimum,
                                left,
                                operator,
                            });
                            if self.peek() == "(*" || jobs.len() + 2 > MAX_JOBS {
                                jobs.push(Job::AfterOperatorAttributes {
                                    precedence,
                                    right,
                                    inside,
                                });
                                jobs.push(Job::DropAttributes);
                                jobs.push(Job::Attributes);
                            } else {
                                jobs.push(Self::operand(self.at, precedence, right, inside));
                            }
                        } else {
                            values.push(Value::Expression(left));
                        }
                    }
                },
                Job::Unary {
                    start,
                    minimum,
                    operator,
                } => {
                    let expression = values.pop().unwrap().expression();
                    if matches!(operator.as_str(), "++" | "--") && !self.variable_lvalue(expression)
                    {
                        return Err(self.error("increment or decrement requires a variable lvalue"));
                    }
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Unary {
                            operator,
                            expression,
                            postfix: false,
                        },
                    )?;
                }
                Job::Group { start, minimum } => {
                    let expression = values.pop().unwrap().expression();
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
                        if !self.variable_lvalue(expression) {
                            return Err(
                                self.error("expected variable lvalue before assignment operator")
                            );
                        }
                        let operator = self.peek().to_owned();
                        self.at += 1;
                        jobs.push(Job::GroupAssignment {
                            start,
                            minimum,
                            left: expression,
                            operator,
                        });
                        jobs.push(Job::Expression(0));
                    } else if self.eat(":") {
                        jobs.push(Job::GroupTypical {
                            start,
                            minimum,
                            first: expression,
                        });
                        jobs.push(Job::Expression(0));
                    } else {
                        self.expect(")")?;
                        self.tail(&mut jobs, start, minimum, ExprKind::Group(expression))?;
                    }
                }
                Job::GroupAssignment {
                    start,
                    minimum,
                    left,
                    operator,
                } => {
                    let right = values.pop().unwrap().expression();
                    self.expect(")")?;
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Assignment {
                            left,
                            operator,
                            right,
                        },
                    )?;
                }
                Job::Tagged {
                    start,
                    minimum,
                    member,
                } => {
                    let value = Some(values.pop().unwrap().expression());
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Tagged { member, value },
                    )?;
                }
                Job::Copy { start, minimum } => {
                    let value = values.pop().unwrap().expression();
                    self.tail(&mut jobs, start, minimum, ExprKind::Copy(value))?;
                }
                Job::GroupTypical {
                    start,
                    minimum,
                    first,
                } => {
                    let typical = values.pop().unwrap().expression();
                    self.expect(":")?;
                    jobs.push(Job::GroupMaximum {
                        start,
                        minimum,
                        first,
                        typical,
                    });
                    jobs.push(Job::Expression(0));
                }
                Job::GroupMaximum {
                    start,
                    minimum,
                    first,
                    typical,
                } => {
                    let maximum = values.pop().unwrap().expression();
                    self.expect(")")?;
                    let expression = self.node(
                        start,
                        ExprKind::MinTypMax {
                            minimum: first,
                            typical,
                            maximum,
                        },
                    )?;
                    self.tail(&mut jobs, start, minimum, ExprKind::Group(expression))?;
                }
                Job::Binary {
                    start,
                    minimum,
                    left,
                    operator,
                } => {
                    let right = values.pop().unwrap().expression();
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Binary {
                            left,
                            operator,
                            right,
                        },
                    )?;
                }
                Job::Then {
                    start,
                    minimum,
                    condition,
                } => {
                    let then_expression = values.pop().unwrap().expression();
                    self.expect(":")?;
                    jobs.push(Job::Else {
                        start,
                        minimum,
                        condition,
                        then_expression,
                    });
                    jobs.push(Job::Expression(2));
                }
                Job::Else {
                    start,
                    minimum,
                    condition,
                    then_expression,
                } => {
                    let else_expression = values.pop().unwrap().expression();
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Conditional {
                            condition,
                            then_expression,
                            else_expression,
                        },
                    )?;
                }
                Job::Call {
                    start,
                    minimum,
                    left,
                    kind: call,
                } => {
                    if call == CallKind::Assertion {
                        // A sequence method is a Boolean primary anywhere in
                        // the term (16.9.11, 16.13). Wait for the suffix
                        // before distinguishing it from an ordinary call.
                        if (self.expression_context != ExpressionContext::Sequence(start)
                            || self.peek() == ".")
                            && !self.sequence_method_at(0)
                        {
                            return Err(
                                self.error("expected a sequence method after an event argument")
                            );
                        }
                        if !self.syntax_only {
                            return Err(self.unsupported_at(
                                self.range(start),
                                "event arguments in property or sequence instances",
                            ));
                        }
                    }
                    let arguments = values.pop().unwrap().arguments();
                    let kind = if call == CallKind::Parameterized {
                        ExprKind::Parameterized {
                            expression: left,
                            arguments,
                        }
                    } else {
                        ExprKind::Call {
                            expression: left,
                            arguments,
                        }
                    };
                    // A sequence instance can be followed by a method,
                    // but is not itself a primary of an expression (A.8.4).
                    if call == CallKind::Assertion && self.peek() != "." {
                        values.push(Value::Expression(self.node(start, kind)?));
                    } else {
                        self.tail(&mut jobs, start, minimum, kind)?;
                    }
                }
                Job::ArrayMethodWith {
                    start,
                    minimum,
                    left,
                } => {
                    let predicate = values.pop().unwrap().expression();
                    self.expect(")")?;
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::ArrayMethodWith {
                            expression: left,
                            predicate,
                        },
                    )?;
                }
                Job::Select {
                    start,
                    minimum,
                    left,
                } => {
                    let dimension = values.pop().unwrap().dimension();
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Select {
                            expression: left,
                            dimension: Box::new(dimension),
                        },
                    )?;
                }
                Job::Cast {
                    start,
                    minimum,
                    target,
                } => {
                    let expression = values.pop().unwrap().expression();
                    self.expect(")")?;
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Cast { target, expression },
                    )?;
                }
                Job::CallArgumentsAfterAttributes => {
                    assert!(matches!(values.pop(), Some(Value::Attributes)));
                    if self.peek() == "(" {
                        jobs.push(Job::Arguments);
                    } else {
                        values.push(Value::Arguments(Vec::new()));
                    }
                }
                Job::Arguments => {
                    self.expect("(")?;
                    if self.eat(")") {
                        values.push(Value::Arguments(Vec::new()));
                    } else {
                        jobs.push(Job::Argument {
                            arguments: Vec::new(),
                        });
                    }
                }
                Job::Argument { mut arguments } => {
                    let name = if self.eat(".") {
                        let name = self.name()?;
                        self.expect("(")?;
                        Some(name)
                    } else {
                        // The executable path diagnoses this during argument binding.
                        // A positional slot, even an empty one, cannot follow a named
                        // argument (IEEE 1800-2023 11.12, 13.5.4).
                        if self.syntax_only
                            && arguments.last().is_some_and(|arg| arg.name.is_some())
                        {
                            return Err(self.error("a positional actual after a named one"));
                        }
                        None
                    };
                    let empty = if name.is_some() {
                        self.eat(")")
                    } else {
                        matches!(self.peek(), "," | ")")
                    };
                    if empty {
                        arguments.push(Argument { name, value: None });
                        jobs.push(Job::ArgumentsNext { arguments });
                    } else if self.peek() == "@"
                        && name.is_none()
                        && arguments.len() == 1
                        && let Some(event) = self.sampled_event_argument(jobs.last())?
                    {
                        arguments.push(Argument {
                            name,
                            value: Some(event),
                        });
                        self.expect(")")?;
                        values.push(Value::Arguments(arguments));
                    } else {
                        let event = self.begin_event_argument(jobs.last_mut());
                        let named = name.is_some();
                        jobs.push(Job::ArgumentValue { arguments, name });
                        if event {
                            values.push(Value::Expression(self.event_actual(named)?));
                        } else {
                            jobs.push(Job::Expression(0));
                        }
                    }
                }
                Job::ArgumentValue {
                    mut arguments,
                    name,
                } => {
                    let value = Some(values.pop().unwrap().expression());
                    if name.is_some() {
                        self.expect(")")?;
                    }
                    arguments.push(Argument { name, value });
                    jobs.push(Job::ArgumentsNext { arguments });
                }
                Job::ArgumentsNext { arguments } => {
                    if self.eat(")") {
                        values.push(Value::Arguments(arguments));
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::Argument { arguments });
                    }
                }
                Job::Dimension | Job::ValueRange => {
                    let value_range = matches!(job, Job::ValueRange);
                    let start = self.at;
                    self.expect("[")?;
                    if self.eat("]") {
                        values.push(Value::Dimension(Dimension {
                            kind: DimensionKind::Unsized,
                            tokens: self.range(start),
                        }));
                    } else if self.eat("*") {
                        self.expect("]")?;
                        values.push(Value::Dimension(Dimension {
                            kind: DimensionKind::Wildcard,
                            tokens: self.range(start),
                        }));
                    } else {
                        jobs.push(Job::DimensionLeft { start, value_range });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::DimensionLeft { start, value_range } => {
                    let left = values.pop().unwrap().expression();
                    if matches!(self.peek(), "+/-" | "+%-") {
                        return Err(self.unsupported("tolerance range (IEEE 1800-2023 11.4.13)"));
                    }
                    if matches!(self.peek(), ":" | "+:" | "-:") {
                        let operator = self.peek().to_owned();
                        self.at += 1;
                        jobs.push(Job::DimensionRight {
                            value_range,
                            start,
                            left,
                            operator,
                        });
                        jobs.push(Job::Expression(0));
                    } else {
                        self.expect("]")?;
                        let kind = if self.unbounded(left) {
                            DimensionKind::Queue(None)
                        } else {
                            DimensionKind::Index(left)
                        };
                        values.push(Value::Dimension(Dimension {
                            kind,
                            tokens: self.range(start),
                        }));
                    }
                }
                Job::DimensionRight {
                    value_range,
                    start,
                    left,
                    operator,
                } => {
                    let right = values.pop().unwrap().expression();
                    self.expect("]")?;
                    let kind = if operator == ":" {
                        if !value_range && self.unbounded(left) {
                            DimensionKind::Queue(Some(right))
                        } else {
                            DimensionKind::Range { left, right }
                        }
                    } else {
                        DimensionKind::Indexed {
                            base: left,
                            operator,
                            width: right,
                        }
                    };
                    values.push(Value::Dimension(Dimension {
                        kind,
                        tokens: self.range(start),
                    }));
                }
                Job::List { end, stream } => {
                    if self.eat(end) {
                        values.push(Value::List(Vec::new()));
                    } else {
                        jobs.push(Job::ListValue {
                            end,
                            stream,
                            values: Vec::new(),
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::ListValue {
                    end,
                    stream,
                    values: mut list,
                } => {
                    let expression = values.pop().unwrap().expression();
                    if stream && self.eat("with") {
                        jobs.push(Job::StreamRange {
                            end,
                            expression,
                            values: list,
                        });
                        jobs.push(Job::Dimension);
                    } else {
                        list.push(expression);
                        jobs.push(Job::ListNext {
                            end,
                            stream,
                            values: list,
                        });
                    }
                }
                Job::StreamRange {
                    end,
                    expression,
                    values: mut list,
                } => {
                    let dimension = Box::new(values.pop().unwrap().dimension());
                    let start = self
                        .indices
                        .binary_search(&self.expressions[expression.0].tokens.start)
                        .expect("expression begins at a significant token");
                    list.push(self.node(
                        start,
                        ExprKind::StreamSelect {
                            expression,
                            dimension,
                        },
                    )?);
                    jobs.push(Job::ListNext {
                        end,
                        stream: true,
                        values: list,
                    });
                }
                Job::ListNext {
                    end,
                    stream,
                    values: list,
                } => {
                    if self.eat(end) {
                        values.push(Value::List(list));
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::ListValue {
                            end,
                            stream,
                            values: list,
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::Concat { start, minimum } => {
                    self.expect("{")?;
                    if self.eat("}") {
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Concatenation(Vec::new()),
                        )?;
                        continue;
                    }
                    if matches!(self.peek(), "<<" | ">>") {
                        let operator = self.peek().to_owned();
                        self.at += 1;
                        if self.eat("{") {
                            jobs.push(Job::Stream {
                                start,
                                minimum,
                                operator,
                                slice: None,
                            });
                            jobs.push(Job::List {
                                end: "}",
                                stream: true,
                            });
                        } else {
                            jobs.push(Job::StreamSlice {
                                start,
                                minimum,
                                operator,
                            });
                            jobs.push(Job::Expression(0));
                        }
                    } else {
                        jobs.push(Job::ConcatFirst { start, minimum });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::ConcatFirst { start, minimum } => {
                    let first = values.pop().unwrap().expression();
                    if self.eat("{") {
                        jobs.push(Job::Replication {
                            start,
                            minimum,
                            count: first,
                        });
                        jobs.push(Job::List {
                            end: "}",
                            stream: false,
                        });
                    } else if self.eat("}") {
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Concatenation(vec![first]),
                        )?;
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::ConcatValue {
                            start,
                            minimum,
                            values: vec![first],
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::ConcatValue {
                    start,
                    minimum,
                    values: mut list,
                } => {
                    list.push(values.pop().unwrap().expression());
                    if self.eat("}") {
                        self.tail(&mut jobs, start, minimum, ExprKind::Concatenation(list))?;
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::ConcatValue {
                            start,
                            minimum,
                            values: list,
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::Replication {
                    start,
                    minimum,
                    count,
                } => {
                    let expressions = values.pop().unwrap().list();
                    self.expect("}")?;
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Replication { count, expressions },
                    )?;
                }
                Job::StreamSlice {
                    start,
                    minimum,
                    operator,
                } => {
                    let slice = Some(values.pop().unwrap().expression());
                    self.expect("{")?;
                    jobs.push(Job::Stream {
                        start,
                        minimum,
                        operator,
                        slice,
                    });
                    jobs.push(Job::List {
                        end: "}",
                        stream: true,
                    });
                }
                Job::Stream {
                    start,
                    minimum,
                    operator,
                    slice,
                } => {
                    let expressions = values.pop().unwrap().list();
                    self.expect("}")?;
                    self.tail(
                        &mut jobs,
                        start,
                        minimum,
                        ExprKind::Streaming {
                            operator,
                            slice,
                            expressions,
                        },
                    )?;
                }
                Job::Pattern {
                    start,
                    minimum,
                    target,
                } => {
                    self.expect("{")?;
                    if self.eat("}") {
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Pattern {
                                target,
                                items: Vec::new(),
                            },
                        )?;
                    } else {
                        jobs.push(Job::PatternFirst {
                            start,
                            minimum,
                            target,
                            items: Vec::new(),
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::PatternFirst {
                    start,
                    minimum,
                    target,
                    mut items,
                } => {
                    let first = values.pop().unwrap().expression();
                    if self.eat(":") {
                        jobs.push(Job::PatternValue {
                            start,
                            minimum,
                            target,
                            items,
                            key: first,
                        });
                        jobs.push(Job::Expression(0));
                    } else if self.eat("{") {
                        jobs.push(Job::PatternReplication {
                            start,
                            minimum,
                            target,
                            items,
                            count: first,
                        });
                        jobs.push(Job::List {
                            end: "}",
                            stream: false,
                        });
                    } else {
                        items.push(PatternItem {
                            key: None,
                            value: first,
                        });
                        jobs.push(Job::PatternNext {
                            start,
                            minimum,
                            target,
                            items,
                        });
                    }
                }
                Job::PatternValue {
                    start,
                    minimum,
                    target,
                    mut items,
                    key,
                } => {
                    let value = values.pop().unwrap().expression();
                    items.push(PatternItem {
                        key: Some(key),
                        value,
                    });
                    jobs.push(Job::PatternNext {
                        start,
                        minimum,
                        target,
                        items,
                    });
                }
                Job::PatternReplication {
                    start,
                    minimum,
                    target,
                    mut items,
                    count,
                } => {
                    let expressions = values.pop().unwrap().list();
                    let value = self.node(start, ExprKind::Replication { count, expressions })?;
                    items.push(PatternItem { key: None, value });
                    jobs.push(Job::PatternNext {
                        start,
                        minimum,
                        target,
                        items,
                    });
                }
                Job::PatternNext {
                    start,
                    minimum,
                    target,
                    items,
                } => {
                    if self.eat("}") {
                        self.tail(
                            &mut jobs,
                            start,
                            minimum,
                            ExprKind::Pattern { target, items },
                        )?;
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::PatternFirst {
                            start,
                            minimum,
                            target,
                            items,
                        });
                        jobs.push(Job::Expression(0));
                    }
                }
                Job::Set { start } => {
                    self.expect("{")?;
                    jobs.push(Job::SetNext {
                        start,
                        values: Vec::new(),
                    });
                }
                Job::SetNext {
                    start,
                    values: list,
                } => {
                    let dimension = self.peek() == "[";
                    jobs.push(Job::SetValue {
                        start,
                        values: list,
                        dimension,
                        value_start: self.at,
                    });
                    jobs.push(if dimension {
                        Job::ValueRange
                    } else {
                        Job::Expression(0)
                    });
                }
                Job::SetValue {
                    start,
                    values: mut list,
                    dimension,
                    value_start,
                } => {
                    let value = values.pop().unwrap();
                    list.push(if dimension {
                        value.dimension()
                    } else {
                        Dimension {
                            kind: DimensionKind::Index(value.expression()),
                            tokens: self.range(value_start),
                        }
                    });
                    if self.eat("}") {
                        let expression = self.node(start, ExprKind::Set(list))?;
                        values.push(Value::Expression(expression));
                    } else {
                        self.expect(",")?;
                        jobs.push(Job::SetNext {
                            start,
                            values: list,
                        });
                    }
                }
            }
        }
        debug_assert!(type_jobs.is_empty());
        debug_assert_eq!(values.len(), 1);
        let result = values.pop().unwrap();
        // Keep common capacities without pinning an unusually deep
        // expression's storage until the end of the file.
        if jobs.capacity() <= 4096 {
            self.expression_jobs = jobs;
        }
        if type_jobs.capacity() <= 4096 {
            self.type_jobs = type_jobs;
        }
        if values.capacity() <= 4096 {
            self.expression_values = values;
        }
        Ok(result)
    }
    pub(super) fn unbounded(&self, id: ExprId) -> bool {
        matches!(&self.expressions[id.0].kind,ExprKind::Name(name) if name.spelling=="$")
    }
}

// IEEE 1800-2023 11.3.2, Table 11-2: power is left associative,
// below unary; conditional and implication are right associative.
fn binding_power(operator: &str) -> Option<(u8, bool)> {
    Some((
        match operator {
            "->" | "<->" => return Some((1, true)),
            "||" => 3,
            "&&" => 4,
            "|" => 5,
            "^" | "~^" | "^~" => 6,
            "&" => 7,
            "==" | "!=" | "===" | "!==" | "==?" | "!=?" => 8,
            "<" | "<=" | ">" | ">=" | "inside" => 9,
            "<<" | ">>" | "<<<" | ">>>" => 10,
            "+" | "-" => 11,
            "*" | "/" | "%" => 12,
            "**" => 13,
            _ => return None,
        },
        false,
    ))
}
pub(super) fn builtin(word: &str) -> bool {
    matches!(
        word,
        "bit"
            | "logic"
            | "reg"
            | "byte"
            | "shortint"
            | "int"
            | "longint"
            | "integer"
            | "time"
            | "real"
            | "shortreal"
            | "realtime"
            | "string"
            | "chandle"
            | "event"
            | "void"
    )
}

/// A sized or unsized based literal spelled up to its base, such as `5'd`.
fn based_without_digits(value: &str) -> bool {
    let based = value
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c.is_ascii_whitespace());
    let Some(base) = based.strip_prefix('\'') else {
        return false;
    };
    let base = base.strip_prefix(['s', 'S']).unwrap_or(base);
    matches!(base, "b" | "B" | "o" | "O" | "d" | "D" | "h" | "H")
}

fn constant_dimension_operands(dimension: &Dimension, pending: &mut Vec<ExprId>) {
    match dimension.kind {
        DimensionKind::Index(value) => pending.push(value),
        DimensionKind::Range { left, right } => pending.extend([left, right]),
        DimensionKind::Indexed { base, width, .. } => pending.extend([base, width]),
        DimensionKind::Queue(Some(value)) => pending.push(value),
        DimensionKind::Unsized | DimensionKind::Queue(None) | DimensionKind::Wildcard => {}
    }
}

/// The name of the system function a vendor alias stands for: `$psprintf`,
/// which simulators accept as `$sformatf` (IEEE 1800-2023 21.3.3), is taken
/// as it (a documented deviation).
fn system_alias(token: crate::TokenView<'_>) -> &str {
    match (token.kind, token.text) {
        (TokenKind::SystemIdentifier, "$psprintf") => "$sformatf",
        (_, text) => text,
    }
}
