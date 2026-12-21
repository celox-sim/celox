//! Property specifications and named sequence and property declarations in
//! the Boolean subset (IEEE 1800-2023 16.8, 16.12), and the substitution of
//! their instances in the concurrent assertions of a design element.
mod arguments;

use super::*;
use fxhash::FxHashMap as HashMap;

type SequenceExpr = crate::SequenceExpr<CycleDelayBound>;

/// Sequence and property operators, and the starts of assertion variable
/// declarations, outside the Boolean subset. A declaration using one keeps
/// its captured grammar boundary.
const TEMPORAL: &[&str] = &[
    "[*",
    "[=",
    "[->",
    "|=>",
    "#-#",
    "#=#",
    "@",
    "and",
    "or",
    "iff",
    "implies",
    "throughout",
    "within",
    "intersect",
    "strong",
    "weak",
    "nexttime",
    "s_nexttime",
    "always",
    "s_always",
    "eventually",
    "s_eventually",
    "accept_on",
    "reject_on",
    "sync_accept_on",
    "sync_reject_on",
    "first_match",
    "if",
    "case",
    "var",
];

/// The sequence operators `or`, `and`, `intersect` and `throughout`
/// (16.9.5 to 16.9.7, 16.9.9), and the clocking event of a subsequence
/// (16.13): with a cycle delay, the words that make a sequence of what would
/// otherwise be a Boolean expression.
const SEQUENCE_WORDS: &[&str] = &["or", "and", "intersect", "throughout", "@"];

/// The until operators (16.12.12).
const UNTIL_WORDS: &[&str] = &["until", "s_until", "until_with", "s_until_with"];

/// The most Boolean operands of one property specification.
const MAX_SEQUENCE_OPERANDS: usize = 1024;

/// The most groups and clocked subsequences one sequence nests.
const MAX_SEQUENCE_DEPTH: usize = 64;

/// The clock an explicitly clocked nonleading operand needs from its caller.
#[derive(Clone, Copy)]
struct ClockRequirement {
    clock: TimingControlId,
    declaration: AssertionDeclarationId,
    tokens: TokenRange,
    consequent: bool,
}

#[derive(Clone, Copy)]
struct ResolvedDeclaration {
    body: PropertySpec,
    required: Option<ClockRequirement>,
}

impl Parser<'_> {
    /// The offset after the clocking event `@(...)` or `@name` that starts at
    /// `offset`, whose event expression may use `or`, `,` and `iff` (IEEE
    /// 1800-2023 9.4.2); `offset` itself when no clocking event starts there.
    pub(super) fn past_clocking_event(&self, offset: usize) -> usize {
        if self.nth(offset) != "@" {
            return offset;
        }
        if self.nth(offset + 1) != "(" {
            return offset + 2;
        }
        self.past_parentheses(offset + 1)
    }

    fn past_parentheses(&self, offset: usize) -> usize {
        let mut depth = 0usize;
        let mut at = offset;
        loop {
            match self.nth(at) {
                "" => return at,
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
            at += 1;
        }
    }

    /// Whether the word at `offset` of a property, after its leading clock,
    /// is outside the Boolean subset; `iff` of `disable iff` is not.
    pub(super) fn temporal(&self, word: &str, offset: usize) -> bool {
        // `##[*]` and `##[+]` are shorthand for open delay ranges
        // (16.7). A bare `[*]` or `[+]` after a sequence is repetition.
        if word == "[" {
            return matches!(self.nth(offset + 1), "*" | "+")
                && self.nth(offset + 2) == "]"
                && (offset == 0 || self.nth(offset - 1) != "##");
        }
        TEMPORAL.contains(&word)
            && !(word == "iff" && self.nth(offset - 1) == "disable")
            && word != "|=>"
            && !SEQUENCE_WORDS.contains(&word)
    }

    /// `[clocking_event] [disable iff (expression)] sequence [|-> sequence]`
    /// (16.7, 16.12). A sequence declaration has neither `disable iff` nor an
    /// implication. A Boolean property of one step, also behind `|->`, has no
    /// `sequence`.
    pub(super) fn property_spec(
        &mut self,
        sequence: bool,
        locals: Vec<SequenceLocal>,
    ) -> Result<PropertySpec> {
        self.sequence_operands = 0;
        self.sequence_depth = 0;
        let clock = if self.peek() == "@" {
            Some(self.typed_timing_control()?)
        } else {
            None
        };
        let disable = if !sequence && self.eat("disable") {
            self.expect("iff")?;
            Some(self.parenthesized_expression()?)
        } else {
            None
        };
        let groups = if sequence {
            0
        } else {
            self.implication_groups(0)
        };
        self.at += groups;
        let property = self.property_body(sequence, locals, clock, disable)?;
        for _ in 0..groups {
            self.expect(")")?;
        }
        Ok(property)
    }

    /// The enclosing assertion, declaration or checker instance consumes
    /// the delimiter. An ordered checker actual can end at a comma (17.3).
    fn property_ends_at(&self, offset: usize) -> bool {
        matches!(self.nth(offset), ")" | "," | ";" | "endproperty")
    }

    /// Count opening parentheses that enclose an implication (16.12).
    /// Parentheses closed before the operator belong to its antecedent,
    /// which can also contain sequence match items.
    fn implication_groups(&self, start: usize) -> usize {
        let mut at = start;
        while self.nth(at) == "(" {
            at += 1;
        }
        let mut groups = at - start;
        let mut depth = groups;
        let mut implication = None;
        while depth != 0 {
            match self.nth(at) {
                "" | ";" => return 0,
                ")" => depth -= 1,
                word => {
                    groups = groups.min(depth);
                    if word == "(" {
                        depth += 1;
                    } else if matches!(word, "|->" | "|=>") {
                        implication = Some(depth);
                    }
                }
            }
            at += 1;
        }
        if implication == Some(groups) && self.property_ends_at(at) {
            groups
        } else {
            0
        }
    }

    /// Depth of the property expression after an optional disabling condition.
    pub(super) fn wrapped_implication_depth(&self, after_clock: usize) -> usize {
        let body = if self.nth(after_clock) == "disable"
            && self.nth(after_clock + 1) == "iff"
            && self.nth(after_clock + 2) == "("
        {
            self.past_parentheses(after_clock + 2)
        } else {
            after_clock
        };
        self.implication_groups(body)
    }

    fn property_body(
        &mut self,
        sequence: bool,
        locals: Vec<SequenceLocal>,
        clock: Option<TimingControlId>,
        disable: Option<ExprId>,
    ) -> Result<PropertySpec> {
        if !sequence && self.peek() == "(" && self.group_holds_until() {
            let until = self.parenthesized_until(None, false, &locals)?;
            return Ok(PropertySpec {
                clock,
                disable,
                ..until
            });
        }
        // `not` binds below sequence concatenation and intersection but
        // above property `and` and `or` (Table 16-3). Never consume a
        // lower-precedence operator as part of the negated sequence.
        let mut negations = 0;
        let mut wrappers = 0;
        if !sequence {
            loop {
                let mut open = 0;
                while self.nth(open) == "(" {
                    open += 1;
                }
                if self.nth(open) != "not" {
                    break;
                }
                self.at += open + 1;
                wrappers += open;
                negations += 1;
            }
        }
        let first = if negations != 0 {
            let operand = self.sequence_intersect()?;
            for _ in 0..wrappers {
                self.expect(")")?;
            }
            if !self.property_ends_at(0) {
                return Err(self.unsupported("compound property with a negated operand"));
            }
            operand
        } else {
            self.sequence_expr()?
        };
        if !sequence && let Some(until) = self.until_property(None, &first, false, &locals)? {
            return Ok(PropertySpec {
                clock,
                disable,
                ..until
            });
        }
        let (antecedent, consequent) = if !sequence && matches!(self.peek(), "|->" | "|=>") {
            let next = self.peek() == "|=>";
            self.at += 1;
            if self.peek() == "(" && self.group_holds_until() {
                let until = self.parenthesized_until(Some(&first), next, &locals)?;
                return Ok(PropertySpec {
                    clock,
                    disable,
                    ..until
                });
            }
            let consequent = self.sequence_expr()?;
            if let Some(until) = self.until_property(Some(&first), &consequent, next, &locals)? {
                return Ok(PropertySpec {
                    clock,
                    disable,
                    ..until
                });
            }
            // `|=>` is `|-> ##1` (16.12.7).
            let consequent = if next {
                SequenceExpr::Concat {
                    left: None,
                    delay: CycleDelay {
                        min: CycleDelayBound::Ticks(1),
                        max: Some(CycleDelayBound::Ticks(1)),
                    },
                    right: Box::new(consequent),
                }
            } else {
                consequent
            };
            (Some(first), consequent)
        } else {
            (None, first)
        };
        // `p iff q` binds tighter than an implication (Table 16-3), so it is
        // the consequent's: both of its operands are Boolean here.
        let equivalent = if !sequence && self.peek() == "iff" {
            self.at += 1;
            let right = self.sequence_expr()?;
            match (consequent.boolean(), right.boolean()) {
                (Some(_), Some(right))
                    if locals.is_empty()
                        && antecedent
                            .as_ref()
                            .is_none_or(|antecedent| antecedent.boolean().is_some())
                        && self.peek() != "iff" =>
                {
                    Some(right)
                }
                _ => return Err(self.unsupported("iff of properties over cycles")),
            }
        } else {
            None
        };
        if locals.is_empty()
            && let Some(condition) = consequent.boolean()
            && antecedent
                .as_ref()
                .is_none_or(|antecedent| antecedent.boolean().is_some())
        {
            return Ok(PropertySpec {
                clock,
                disable,
                negations,
                antecedent: antecedent.and_then(|antecedent| antecedent.boolean()),
                condition,
                equivalent,
                sequence: None,
                until: None,
            });
        }
        let condition = consequent
            .booleans()
            .last()
            .expect("a sequence has a Boolean expression")
            .expression;
        let id = SequenceId(self.sequences.len());
        self.sequences.push(Sequence {
            antecedent,
            consequent,
            locals,
        });
        Ok(PropertySpec {
            clock,
            disable,
            negations,
            antecedent: None,
            condition,
            equivalent: None,
            sequence: Some(id),
            until: None,
        })
    }

    /// The until property (16.12.12) whose left operand is `left`, when an
    /// until operator follows it: the property, or the consequent of `|->`
    /// or, `next`, `|=>` with antecedent `antecedent`. The clock and
    /// `disable iff` are the caller's. Its operands are Boolean, of a
    /// declaration without local variables; an until binds looser than the
    /// sequence operators and tighter than an implication (Table 16-3).
    fn until_property(
        &mut self,
        antecedent: Option<&SequenceExpr>,
        left: &SequenceExpr,
        next: bool,
        locals: &[SequenceLocal],
    ) -> Result<Option<PropertySpec>> {
        let (strong, overlapping) = match self.peek() {
            word if !UNTIL_WORDS.contains(&word) => return Ok(None),
            "until" => (false, false),
            "s_until" => (true, false),
            "until_with" => (false, true),
            "s_until_with" => (true, true),
            _ => unreachable!("an until operator"),
        };
        self.at += 1;
        let right = self.sequence_expr()?;
        if !locals.is_empty() || left.boolean().is_none() || right.boolean().is_none() {
            return Err(
                self.unsupported("until property of operands other than Boolean expressions")
            );
        }
        self.until_ends()?;
        // The implication may start with a sequence over cycles. Keep it
        // for elaboration, where its bounds can use instance parameters.
        // UntilSpec::next already carries the extra tick of |=>.
        let sequence = antecedent
            .filter(|expr| expr.boolean().is_none())
            .map(|expr| {
                let id = SequenceId(self.sequences.len());
                self.sequences.push(Sequence {
                    antecedent: Some(expr.clone()),
                    consequent: left.clone(),
                    locals: Vec::new(),
                });
                id
            });
        Ok(Some(PropertySpec {
            clock: None,
            disable: None,
            negations: 0,
            antecedent: antecedent.and_then(SequenceExpr::boolean),
            condition: left.boolean().expect("a Boolean left operand"),
            equivalent: None,
            sequence,
            until: Some(UntilSpec {
                release: right.boolean().expect("a Boolean right operand"),
                strong,
                overlapping,
                next,
            }),
        }))
    }

    /// An until property in parentheses (see [`Self::until_property`]).
    fn parenthesized_until(
        &mut self,
        antecedent: Option<&SequenceExpr>,
        next: bool,
        locals: &[SequenceLocal],
    ) -> Result<PropertySpec> {
        // Each parenthesis nests as a group of a sequence does.
        self.enter_sequence()?;
        self.expect("(")?;
        let until = if self.peek() == "(" && self.group_holds_until() {
            self.parenthesized_until(antecedent, next, locals)?
        } else {
            let left = self.sequence_expr()?;
            match self.until_property(antecedent, &left, next, locals)? {
                Some(until) => until,
                None => {
                    return Err(self.unsupported(
                        "until property as an operand of a sequence or property operator",
                    ));
                }
            }
        };
        self.expect(")")?;
        self.sequence_depth -= 1;
        self.until_ends()?;
        Ok(until)
    }

    /// An until property ends the property: it is no operand of another
    /// property operator here.
    fn until_ends(&self) -> Result<()> {
        if self.property_ends_at(0) {
            return Ok(());
        }
        Err(self.unsupported("until property as an operand of a sequence or property operator"))
    }

    /// Whether the parenthesis at the cursor holds an until operator, also
    /// in parentheses of its own.
    fn group_holds_until(&self) -> bool {
        let mut depth = 0usize;
        let mut offset = 0;
        loop {
            match self.nth(offset) {
                "" => return false,
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return false;
                    }
                }
                word if depth >= 1 && UNTIL_WORDS.contains(&word) => return true,
                _ => {}
            }
            offset += 1;
        }
    }

    /// A sequence expression of the supported subset of Syntax 16-3: `or`
    /// (16.9.7) of `and` (16.9.5) of `intersect` (16.9.6) of
    /// concatenations, each binding tighter than the one before it, all
    /// left-associative (Table 16-1).
    fn sequence_expr(&mut self) -> Result<SequenceExpr> {
        let mut left = self.sequence_and()?;
        while self.eat("or") {
            let right = self.sequence_and()?;
            left = SequenceExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn sequence_and(&mut self) -> Result<SequenceExpr> {
        let mut left = self.sequence_intersect()?;
        while self.eat("and") {
            let right = self.sequence_intersect()?;
            left = SequenceExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn sequence_intersect(&mut self) -> Result<SequenceExpr> {
        let mut left = self.sequence_throughout()?;
        while self.eat("intersect") {
            let right = self.sequence_throughout()?;
            left = SequenceExpr::Intersect(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    /// `condition throughout sequence` (16.9.9), right-associative and
    /// binding looser than a cycle delay (Table 16-1), or a concatenation.
    fn sequence_throughout(&mut self) -> Result<SequenceExpr> {
        let left = self.sequence_concat()?;
        if !self.eat("throughout") {
            return Ok(left);
        }
        let condition = match left {
            SequenceExpr::Boolean(condition) if condition.items.is_empty() => condition,
            _ => {
                return Err(
                    self.unsupported("throughout whose left operand is not a Boolean expression")
                );
            }
        };
        let sequence = self.sequence_throughout()?;
        Ok(SequenceExpr::Throughout {
            condition,
            sequence: Box::new(sequence),
        })
    }

    /// `[##delay] operand {##delay operand}` (16.7), left to right.
    fn sequence_concat(&mut self) -> Result<SequenceExpr> {
        let mut left = if self.peek() == "##" {
            None
        } else {
            Some(self.sequence_operand()?)
        };
        while self.eat("##") {
            let delay = self.cycle_delay_range()?;
            let right = self.sequence_operand()?;
            left = Some(SequenceExpr::Concat {
                left: left.map(Box::new),
                delay,
                right: Box::new(right),
            });
        }
        left.ok_or_else(|| self.unsupported("empty sequence"))
    }

    /// A parenthesized sequence `(s)`, a Boolean expression, or a Boolean
    /// expression with match items `(b, item {, item})` (16.7, 16.10).
    /// Nest a group or a clocked subsequence in the sequence being parsed,
    /// whose parse recurses as deep.
    fn enter_sequence(&mut self) -> Result<()> {
        self.sequence_depth += 1;
        if self.sequence_depth > MAX_SEQUENCE_DEPTH {
            return Err(self.unsupported(format!(
                "sequence with groups or clocked subsequences nested more than {MAX_SEQUENCE_DEPTH} deep"
            )));
        }
        Ok(())
    }

    fn sequence_operand(&mut self) -> Result<SequenceExpr> {
        let operand = self.sequence_primary()?;
        if self.peek() == "[" && matches!(self.nth(1), "*" | "=" | "->") {
            let range = self.repetition_range()?;
            Ok(SequenceExpr::Repeat {
                sequence: Box::new(operand),
                range,
            })
        } else {
            Ok(operand)
        }
    }

    fn sequence_primary(&mut self) -> Result<SequenceExpr> {
        // The tree of a longer one would nest as deep.
        self.sequence_operands += 1;
        if self.sequence_operands > MAX_SEQUENCE_OPERANDS {
            return Err(self.unsupported(format!(
                "property with more than {MAX_SEQUENCE_OPERANDS} Boolean operands and clocking events"
            )));
        }
        // `@(event) s` clocks the rest of the sequence (16.13), which nests
        // in it as in a group.
        if self.peek() == "@" {
            self.enter_sequence()?;
            let clock = self.typed_timing_control()?;
            let sequence = self.sequence_expr()?;
            self.sequence_depth -= 1;
            return Ok(SequenceExpr::Clocked {
                clock,
                sequence: Box::new(sequence),
            });
        }
        if self.peek() == "(" && self.group_holds_until() {
            return Err(
                self.unsupported("until property as an operand of a sequence or property operator")
            );
        }
        if self.peek() == "(" && self.group_holds_sequence() {
            self.enter_sequence()?;
            self.at += 1;
            let group = self.sequence_expr()?;
            self.expect(")")?;
            self.sequence_depth -= 1;
            return Ok(group);
        }
        let start = self.at;
        let has_items = self.peek() == "(" && self.match_items_follow();
        if has_items {
            self.at += 1;
        }
        let expression = self.expression_in(ExpressionContext::Sequence(self.at), 0)?;
        let mut items = Vec::new();
        if has_items {
            while self.eat(",") {
                items.push(self.match_item()?);
            }
            self.expect(")")?;
        }
        Ok(SequenceExpr::Boolean(SequenceBoolean {
            expression,
            items,
            tokens: self.range(start),
        }))
    }

    /// A constant primary or a range of constant expressions (16.7).
    fn cycle_delay_range(&mut self) -> Result<CycleDelay<CycleDelayBound>> {
        let start = self.at;
        if !self.eat("[") {
            let ticks = self.cycle_delay_bound(true)?;
            return Ok(CycleDelay {
                min: ticks,
                max: Some(ticks),
            });
        }
        if matches!(self.peek(), "*" | "+") && self.nth(1) == "]" {
            let min = CycleDelayBound::Ticks(u32::from(self.peek() == "+"));
            self.at += 2;
            return Ok(CycleDelay { min, max: None });
        }
        let min = self.cycle_delay_bound(false)?;
        self.expect(":")?;
        let max = if self.eat("$") {
            None
        } else {
            Some(self.cycle_delay_bound(false)?)
        };
        self.expect("]")?;
        if let (CycleDelayBound::Ticks(low), Some(CycleDelayBound::Ticks(high))) = (min, max)
            && high < low
        {
            return Err(self.error_at(
                self.range(start),
                "cycle delay range whose upper bound is below its lower bound (IEEE 1800-2023 16.7)".to_string(),
            ));
        }
        Ok(CycleDelay { min, max })
    }

    fn cycle_delay_bound(&mut self, primary: bool) -> Result<CycleDelayBound> {
        let first = self.expressions.len();
        let id = if primary {
            // In `##N (a or b)` the parentheses begin the next operand.
            // A system function such as `##$clog2(N)` has its own arguments.
            let start = self.at;
            let call = self.peek().starts_with('$') && self.nth(1) == "(";
            let expression = self.timing_operand()?;
            if call {
                let arguments = self
                    .expression_machine(super::expressions::Job::Arguments)?
                    .arguments();
                self.node(
                    start,
                    ExprKind::Call {
                        expression,
                        arguments,
                    },
                )?
            } else {
                expression
            }
        } else {
            self.expression(0)?
        };
        self.validate_constant_operators(id)?;
        // A primary may contain nested groups. Reject a min:typ:max
        // anywhere inside the delay, including beneath those groups.
        if let Some(expr) = self.expressions[first..]
            .iter()
            .find(|expr| matches!(expr.kind, ExprKind::MinTypMax { .. }))
        {
            return Err(self.error_at(
                expr.tokens,
                "min:typ:max expression in a cycle delay (IEEE 1800-2023 16.7)".to_string(),
            ));
        }
        if let ExprKind::Literal(text) = &self.expressions[id.0].kind
            && let Ok(n) = text.replace('_', "").parse()
        {
            return Ok(CycleDelayBound::Ticks(n));
        }
        Ok(CycleDelayBound::Expression(id))
    }

    /// An end-point test on a sequence instance is a Boolean primary
    /// (IEEE 1800-2023 16.9.11, 16.13.5, A.8.4).
    pub(super) fn sequence_method_at(&self, offset: usize) -> bool {
        self.nth(offset) == "." && matches!(self.nth(offset + 1), "triggered" | "matched")
    }

    /// Sequence syntax propagates out of nested delimiters, except from
    /// arguments of a sequence whose end point is tested. For example,
    /// `(p(posedge clk).triggered) && a` resumes the Boolean expression
    /// after the group, whereas `(p(posedge clk))` groups a sequence.
    fn group_holds_sequence(&self) -> bool {
        let mut parents = Vec::new();
        let mut sequence = false;
        let mut offset = 1; // Past the opening parenthesis.
        loop {
            match self.nth(offset) {
                "" => return false,
                word @ ("(" | "[" | "{") => {
                    if word == "[" && matches!(self.nth(offset + 1), "*" | "=" | "->") {
                        sequence = true;
                    }
                    parents.push(std::mem::take(&mut sequence));
                }
                word @ (")" | "]" | "}") => {
                    let Some(parent) = parents.pop() else {
                        return sequence;
                    };
                    sequence = parent
                        || (sequence && !(word == ")" && self.sequence_method_at(offset + 1)));
                }
                word if matches!(word, "##" | "posedge" | "negedge" | "edge")
                    || SEQUENCE_WORDS.contains(&word) =>
                {
                    sequence = true;
                }
                _ => {}
            }
            offset += 1;
        }
    }

    /// Whether the parenthesis at the cursor holds a comma at its own level,
    /// which a step with match items has and an expression does not.
    fn match_items_follow(&self) -> bool {
        let mut depth = 0usize;
        let mut offset = 0;
        loop {
            match self.nth(offset) {
                "" => return false,
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return false;
                    }
                }
                "," if depth == 1 => return true,
                _ => {}
            }
            offset += 1;
        }
    }

    /// An operator assignment, an increment or decrement, or a subroutine
    /// call (16.10, 16.11).
    fn match_item(&mut self) -> Result<SequenceMatchItem> {
        let expression = self.expression(0)?;
        let operator = self.peek().to_owned();
        if matches!(
            operator.as_str(),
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
            self.at += 1;
            return Ok(SequenceMatchItem::Assign {
                target: expression,
                operator,
                value: Some(self.expression(0)?),
            });
        }
        // As a match item, a prefix and a postfix update have one effect.
        if let ExprKind::Unary {
            operator,
            expression: target,
            ..
        } = &self.expressions[expression.0].kind
            && matches!(operator.as_str(), "++" | "--")
        {
            return Ok(SequenceMatchItem::Assign {
                target: *target,
                operator: operator.clone(),
                value: None,
            });
        }
        Ok(SequenceMatchItem::Call(expression))
    }

    /// A named sequence or property declaration without formal arguments or
    /// assertion variables whose body is a Boolean property specification.
    /// Any other declaration leaves the cursor and arenas unchanged and is
    /// captured as before.
    pub(super) fn assertion_declaration(&mut self) -> Result<Option<AssertionDeclarationId>> {
        let start = self.at;
        let end = if self.peek() == "sequence" {
            "endsequence"
        } else {
            "endproperty"
        };
        // `sequence name ;`, local variables of builtin types, then the body.
        let mut offset = 3;
        while super::expressions::builtin(self.nth(offset)) {
            while !matches!(self.nth(offset), ";" | "") {
                offset += 1;
            }
            offset += 1;
        }
        let mut offset = self.past_clocking_event(offset);
        let body_depth = self.wrapped_implication_depth(offset);
        let mut depth = 0usize;
        loop {
            match self.nth(offset) {
                "" | "endproperty" | "endsequence" if self.nth(offset) != end => return Ok(None),
                word if word == end => break,
                "(" => {
                    depth += 1;
                    offset += 1;
                }
                ")" => {
                    depth = depth.saturating_sub(1);
                    offset += 1;
                }
                // A property's top-level `iff` between Booleans (16.12.8).
                "iff" if depth == body_depth && end == "endproperty" => offset += 1,
                // The event expression of the clock of a subsequence (16.13)
                // may use `or` and `iff`.
                "@" => offset = self.past_clocking_event(offset),
                word if self.temporal(word, offset) => return Ok(None),
                _ => offset += 1,
            }
        }
        let lengths = (
            self.expressions.len(),
            self.types.len(),
            self.timing_controls.len(),
            self.sequences.len(),
            self.attribute_values.len(),
        );
        match self.typed_assertion_declaration(start, end) {
            Ok(Some(declaration)) => {
                let id = AssertionDeclarationId(self.assertion_declarations.len());
                self.assertion_declarations.push(declaration);
                Ok(Some(id))
            }
            Ok(None) | Err(_) => {
                self.at = start;
                self.expressions.truncate(lengths.0);
                self.types.truncate(lengths.1);
                self.timing_controls.truncate(lengths.2);
                self.sequences.truncate(lengths.3);
                self.attribute_values.truncate(lengths.4);
                Ok(None)
            }
        }
    }

    fn typed_assertion_declaration(
        &mut self,
        start: usize,
        end: &str,
    ) -> Result<Option<AssertionDeclaration>> {
        let kind = if self.eat("sequence") {
            AssertionDeclarationKind::Sequence
        } else {
            self.expect("property")?;
            AssertionDeclarationKind::Property
        };
        let name = self.name()?;
        if !self.eat(";") {
            return Ok(None);
        }
        let mut locals = Vec::new();
        // A local declaration, not a leading cast such as `int'(a)`.
        while super::expressions::builtin(self.peek()) && !self.nth(1).starts_with('\'') {
            let data_type = self.data_type()?;
            let mut names = vec![self.name()?];
            while self.eat(",") {
                names.push(self.name()?);
            }
            self.expect(";")?;
            locals.push(SequenceLocal { data_type, names });
        }
        let body = self.property_spec(kind == AssertionDeclarationKind::Sequence, locals)?;
        self.eat(";");
        if !self.eat(end) {
            return Ok(None);
        }
        let end_label = if self.eat(":") {
            Some(self.name()?)
        } else {
            None
        };
        if end_label
            .as_ref()
            .is_some_and(|label| label.value() != name.value())
        {
            return Ok(None);
        }
        Ok(Some(AssertionDeclaration {
            kind,
            name,
            body,
            end_label,
            tokens: self.range(start),
        }))
    }

    /// Substitute the instances of `declarations` in the property of each
    /// concurrent assertion in `assertions`, all items of one design element
    /// outside generate blocks, so that names in a declaration resolve where
    /// they would in the declaration (IEEE 1800-2023 16.8, 16.12). The
    /// assertion then waits for its leading clock.
    pub(super) fn substitute_assertion_instances(
        &mut self,
        declarations: &[AssertionDeclarationId],
        assertions: &[ProcedureId],
        items: &[BodyItemId],
    ) -> Result<()> {
        let mut names = HashMap::default();
        for &id in declarations {
            let name = &self.assertion_declarations[id.0].name;
            if names.insert(name.value().to_owned(), id).is_some() {
                return Err(self.error_at(
                    self.assertion_declarations[id.0].tokens,
                    format!("`{}` is declared twice", name.value()),
                ));
            }
        }
        let context = self.property_context(items, &names)?;
        if assertions.is_empty() {
            return Ok(());
        }
        let default_clock = self.default_assertion_clock(items);
        let mut resolved = HashMap::default();
        for &procedure in assertions {
            let statement = self.procedures[procedure.0].body;
            let StatementKind::Assertion {
                header: AssertionHeader::Concurrent { property, .. },
                ..
            } = self.statements[statement.0].kind
            else {
                continue;
            };
            let property = self.property_arguments(property, &context)?;
            self.resolve_declarations(property, &names, &mut resolved)?;
            let expanded = self.expand_declaration(property, &names, &resolved)?;
            let mut substituted = expanded.body;
            substituted.clock = substituted.clock.or(default_clock);
            self.check_clock_requirement(expanded.required, substituted.clock)?;
            if let StatementKind::Assertion {
                header: AssertionHeader::Concurrent { property, .. },
                ..
            } = &mut self.statements[statement.0].kind
            {
                *property = substituted;
            }
            self.wrap_module_assertion(procedure);
        }
        Ok(())
    }

    /// The declaration a bare (possibly parenthesized) name instantiates.
    fn instance(
        &self,
        id: ExprId,
        names: &HashMap<String, AssertionDeclarationId>,
    ) -> Option<AssertionDeclarationId> {
        match &self.expressions[id.0].kind {
            ExprKind::Group(inner) => self.instance(*inner, names),
            ExprKind::Name(name) => names.get(name.value()).copied(),
            // `s()`: an instance with its optional empty argument list (16.8).
            ExprKind::Call {
                expression,
                arguments,
            } if matches!(
                arguments.as_slice(),
                [] | [Argument {
                    name: None,
                    value: None
                }]
            ) =>
            {
                match &self.expressions[expression.0].kind {
                    ExprKind::Name(name) => names.get(name.value()).copied(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `names` without those that the local variables of the sequence of
    /// `spec` hide in it (IEEE 1800-2023 16.10).
    fn visible_names<'n>(
        &self,
        spec: PropertySpec,
        names: &'n HashMap<String, AssertionDeclarationId>,
    ) -> std::borrow::Cow<'n, HashMap<String, AssertionDeclarationId>> {
        let locals = spec
            .sequence
            .map(|sequence| &self.sequences[sequence.0].locals[..])
            .unwrap_or_default();
        let hidden = || {
            locals
                .iter()
                .flat_map(|local| &local.names)
                .filter(|name| names.contains_key(name.value()))
        };
        if hidden().next().is_none() {
            return std::borrow::Cow::Borrowed(names);
        }
        let mut visible = names.clone();
        for name in hidden() {
            visible.remove(name.value());
        }
        std::borrow::Cow::Owned(visible)
    }

    /// The instances of declarations that `spec` writes as its antecedent or
    /// its condition, or as an operand of its sequence.
    fn instances(
        &self,
        spec: PropertySpec,
        names: &HashMap<String, AssertionDeclarationId>,
    ) -> Vec<(ExprId, AssertionDeclarationId)> {
        let names = &*self.visible_names(spec, names);
        let operands = match spec.sequence {
            None => [spec.antecedent, Some(spec.condition)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            Some(sequence) => {
                let sequence = &self.sequences[sequence.0];
                sequence
                    .antecedent
                    .iter()
                    .chain([&sequence.consequent])
                    .flat_map(SequenceExpr::booleans)
                    .map(|boolean| boolean.expression)
                    .collect()
            }
        };
        operands
            .into_iter()
            .chain(spec.until.map(|until| until.release))
            .filter_map(|expr| self.instance(expr, names).map(|id| (expr, id)))
            .collect()
    }

    /// `tree` with each operand that instantiates a named sequence replaced
    /// by the sequence (16.8): the clock of one, unless the sequence is
    /// clocked alike, becomes `clock` where it leads the tree (16.16.1).
    /// Whether it replaced any.
    fn substitute_sequence_instances(
        &mut self,
        tree: &mut SequenceExpr,
        leading: bool,
        names: &HashMap<String, AssertionDeclarationId>,
        resolved: &HashMap<AssertionDeclarationId, ResolvedDeclaration>,
        clock: &mut Option<TimingControlId>,
        required: &mut Option<ClockRequirement>,
    ) -> Result<bool> {
        let (boolean, condition_leading) = match tree {
            SequenceExpr::Boolean(boolean) => (boolean.clone(), leading),
            SequenceExpr::Repeat { sequence, .. } => {
                return self.substitute_sequence_instances(
                    sequence, leading, names, resolved, clock, required,
                );
            }
            SequenceExpr::Concat { left, right, .. } => {
                let mut changed = false;
                if let Some(left) = left {
                    changed |= self.substitute_sequence_instances(
                        left, leading, names, resolved, clock, required,
                    )?;
                }
                let right_leading = leading && left.is_none();
                changed |= self.substitute_sequence_instances(
                    right,
                    right_leading,
                    names,
                    resolved,
                    clock,
                    required,
                )?;
                return Ok(changed);
            }
            SequenceExpr::Or(left, right)
            | SequenceExpr::And(left, right)
            | SequenceExpr::Intersect(left, right) => {
                let left = self.substitute_sequence_instances(
                    left, leading, names, resolved, clock, required,
                )?;
                let right = self.substitute_sequence_instances(
                    right, leading, names, resolved, clock, required,
                )?;
                return Ok(left || right);
            }
            SequenceExpr::Throughout {
                condition,
                sequence,
            } => {
                if self.instance(condition.expression, names).is_some() {
                    return Err(self.unsupported_at(
                        condition.tokens,
                        "instance of a named sequence as the left operand of throughout",
                    ));
                }
                return self.substitute_sequence_instances(
                    sequence, leading, names, resolved, clock, required,
                );
            }
            // The instances of a clocked subsequence are clocked as it is.
            SequenceExpr::Clocked {
                clock: inner,
                sequence,
            } => {
                let mut inner = Some(*inner);
                let mut local_requirement = None;
                let changed = self.substitute_sequence_instances(
                    sequence,
                    true,
                    names,
                    resolved,
                    &mut inner,
                    &mut local_requirement,
                )?;
                self.check_clock_requirement(local_requirement, inner)?;
                return Ok(changed);
            }
        };
        let Some(id) = self.instance(boolean.expression, names) else {
            return Ok(false);
        };
        let declaration = &self.assertion_declarations[id.0];
        let name = declaration.name.value().to_owned();
        if declaration.kind == AssertionDeclarationKind::Property {
            return Err(self.error_at(
                boolean.tokens,
                format!("property `{name}` is an operand of a sequence (IEEE 1800-2023 16.12)"),
            ));
        }
        if !boolean.items.is_empty() {
            return Err(self.unsupported_at(
                boolean.tokens,
                "match items of an instance of a named sequence",
            ));
        }
        let inner = resolved[&id];
        self.merge_clock_requirement(required, inner.required)?;
        let inner = inner.body;
        if let Some(inner_clock) = inner.clock {
            if clock.is_none() && condition_leading {
                *clock = Some(inner_clock);
            } else {
                self.merge_clock_requirement(
                    required,
                    Some(ClockRequirement {
                        clock: inner_clock,
                        tokens: boolean.tokens,
                        declaration: id,
                        consequent: false,
                    }),
                )?;
            }
        }
        *tree = match inner.sequence {
            Some(sequence) => {
                let body = self.sequences[sequence.0].clone();
                if !body.locals.is_empty() {
                    return Err(self.unsupported_at(
                        boolean.tokens,
                        format!("instance of named sequence `{name}` with local variables inside a sequence"),
                    ));
                }
                body.consequent
            }
            None => SequenceExpr::Boolean(SequenceBoolean {
                expression: inner.condition,
                items: Vec::new(),
                tokens: boolean.tokens,
            }),
        };
        Ok(true)
    }

    /// Substitute the body of each declaration that `spec` instantiates,
    /// directly or through other declarations, into `resolved`. Each
    /// declaration resolves once, after those it instantiates, on an explicit
    /// stack, so a long chain of declarations does not grow the call stack.
    fn resolve_declarations(
        &mut self,
        spec: PropertySpec,
        names: &HashMap<String, AssertionDeclarationId>,
        resolved: &mut HashMap<AssertionDeclarationId, ResolvedDeclaration>,
    ) -> Result<()> {
        let mut pending: Vec<_> = self
            .instances(spec, names)
            .into_iter()
            .map(|(_, id)| id)
            .collect();
        // Declarations whose instances are being resolved: the path from an
        // instance in `spec` to the top of `pending`.
        let mut active = fxhash::FxHashSet::default();
        while let Some(&id) = pending.last() {
            if resolved.contains_key(&id) {
                pending.pop();
                continue;
            }
            let body = self.assertion_declarations[id.0].body;
            if active.insert(id) {
                for (instance, callee) in self.instances(body, names) {
                    if active.contains(&callee) {
                        // Without a temporal operator such a cycle has no
                        // meaning (16.8, 16.12.17).
                        return Err(self.error_at(
                            self.expressions[instance.0].tokens,
                            format!(
                                "`{}` instantiates itself",
                                self.assertion_declarations[callee.0].name.value()
                            ),
                        ));
                    }
                    pending.push(callee);
                }
                continue;
            }
            active.remove(&id);
            let expanded = self.expand_declaration(body, names, resolved)?;
            resolved.insert(id, expanded);
            pending.pop();
        }
        Ok(())
    }

    fn check_clock_requirement(
        &self,
        required: Option<ClockRequirement>,
        actual: Option<TimingControlId>,
    ) -> Result<()> {
        if let Some(required) = required
            && actual.is_none_or(|clock| !self.same_clock(clock, required.clock))
        {
            let name = self.assertion_declarations[required.declaration.0]
                .name
                .value();
            let site = if required.consequent {
                "property: consequent"
            } else {
                "sequence: instance"
            };
            return Err(self.unsupported_at(
                required.tokens,
                format!("multiclocked {site} `{name}` has its own clocking event"),
            ));
        }
        Ok(())
    }

    fn merge_clock_requirement(
        &self,
        required: &mut Option<ClockRequirement>,
        next: Option<ClockRequirement>,
    ) -> Result<()> {
        if let Some(previous) = *required {
            self.check_clock_requirement(next, Some(previous.clock))?;
        } else {
            *required = next;
        }
        Ok(())
    }

    /// A leading instance may supply the enclosing clock. Keep requirements
    /// from nonleading operands until that clock or the caller's is known.
    fn expand_declaration(
        &mut self,
        spec: PropertySpec,
        names: &HashMap<String, AssertionDeclarationId>,
        resolved: &HashMap<AssertionDeclarationId, ResolvedDeclaration>,
    ) -> Result<ResolvedDeclaration> {
        let mut required = None;
        let body = self.substitute_instances(spec, names, resolved, &mut required)?;
        if body.clock.is_some() {
            self.check_clock_requirement(required.take(), body.clock)?;
        }
        Ok(ResolvedDeclaration { body, required })
    }

    /// `spec` with the resolved bodies of the declarations it instantiates.
    fn substitute_instances(
        &mut self,
        spec: PropertySpec,
        names: &HashMap<String, AssertionDeclarationId>,
        resolved: &HashMap<AssertionDeclarationId, ResolvedDeclaration>,
        required: &mut Option<ClockRequirement>,
    ) -> Result<PropertySpec> {
        if spec.until.is_some() {
            if let Some((operand, _)) = self.instances(spec, names).first() {
                return Err(self.unsupported_at(
                    self.expressions[operand.0].tokens,
                    "instance of a named sequence or property as an operand of an until property",
                ));
            }
            return Ok(spec);
        }
        if let Some(sequence) = spec.sequence {
            let names = &*self.visible_names(spec, names);
            let mut body = self.sequences[sequence.0].clone();
            let mut clock = spec.clock;
            let mut changed = false;
            if let Some(antecedent) = &mut body.antecedent {
                changed |= self.substitute_sequence_instances(
                    antecedent, true, names, resolved, &mut clock, required,
                )?;
            }
            let leading = body.antecedent.is_none();
            changed |= self.substitute_sequence_instances(
                &mut body.consequent,
                leading,
                names,
                resolved,
                &mut clock,
                required,
            )?;
            if !changed {
                return Ok(spec);
            }
            let mut result = spec;
            result.condition = body
                .consequent
                .booleans()
                .last()
                .expect("a sequence has a Boolean expression")
                .expression;
            result.clock = clock;
            result.sequence = Some(SequenceId(self.sequences.len()));
            self.sequences.push(body);
            return Ok(result);
        }
        let mut result = spec;
        if let Some(equivalent) = spec.equivalent
            && let Some(operand) = [spec.condition, equivalent]
                .into_iter()
                .find(|&operand| self.instance(operand, names).is_some())
        {
            return Err(self.unsupported_at(
                self.expressions[operand.0].tokens,
                "instance of a named sequence or property as an operand of iff",
            ));
        }
        if let Some(antecedent) = spec.antecedent
            && let Some(id) = self.instance(antecedent, names)
        {
            let declaration = &self.assertion_declarations[id.0];
            if declaration.kind == AssertionDeclarationKind::Property {
                return Err(self.error_at(
                    self.expressions[antecedent.0].tokens,
                    format!(
                        "property `{}` is the antecedent of an implication, which is a sequence (IEEE 1800-2023 16.12.7)",
                        declaration.name.value()
                    ),
                ));
            }
            let inner = resolved[&id];
            self.merge_clock_requirement(required, inner.required)?;
            let inner = inner.body;
            if let Some(sequence) = inner.sequence {
                // The implication of the sequence's steps and the consequent,
                // which starts at the tick of the antecedent's match
                // (16.12.7): a sequence of one tick with match items, or one
                // over cycles.
                let body = self.sequences[sequence.0].clone();
                if body.antecedent.is_some() {
                    return Err(self.unsupported_at(
                        self.expressions[antecedent.0].tokens,
                        "implication as the antecedent of an implication",
                    ));
                }
                if self.instance(spec.condition, names).is_some() {
                    return Err(self.unsupported_at(
                        self.expressions[spec.condition.0].tokens,
                        "instance of a named sequence or property as the consequent of a named sequence",
                    ));
                }
                let id = SequenceId(self.sequences.len());
                self.sequences.push(Sequence {
                    antecedent: Some(body.consequent),
                    consequent: SequenceExpr::Boolean(SequenceBoolean {
                        expression: spec.condition,
                        items: Vec::new(),
                        tokens: self.expressions[spec.condition.0].tokens,
                    }),
                    locals: body.locals,
                });
                result.antecedent = None;
                result.sequence = Some(id);
                result.clock = inner.clock.or(result.clock);
                return Ok(result);
            }
            result.antecedent = Some(inner.condition);
            // The leading clock of `m |-> p` is that of `m` (16.16.1).
            result.clock = inner.clock.or(result.clock);
        }
        let Some(id) = self.instance(spec.condition, names) else {
            return Ok(result);
        };
        let inner = resolved[&id];
        self.merge_clock_requirement(required, inner.required)?;
        let inner = inner.body;
        let name = self.assertion_declarations[id.0].name.value();
        let tokens = self.expressions[spec.condition.0].tokens;
        // An instance with `disable iff` may stand where a property_spec may,
        // after the assertion's clocking event, but is never a property_expr
        // operand under another `disable iff` or an implication (16.12,
        // 16.12.1).
        if inner.disable.is_some()
            && (spec.disable.is_some() || spec.antecedent.is_some() || spec.negations != 0)
        {
            return Err(self.error_at(
                tokens,
                format!(
                    "property `{name}` has `disable iff` and is instantiated in a property expression (IEEE 1800-2023 16.12.1)"
                ),
            ));
        }
        if spec.antecedent.is_none() {
            result.disable = inner.disable.or(spec.disable);
            result.negations += inner.negations;
            result.antecedent = inner.antecedent;
            result.condition = inner.condition;
            result.equivalent = inner.equivalent;
            result.sequence = inner.sequence;
            result.until = inner.until;
            // An explicit leading clock of the instance overrides the
            // incoming one (16.16.1).
            result.clock = inner.clock.or(spec.clock);
            return Ok(result);
        }
        if !inner.negations.is_multiple_of(2) {
            return Err(self.unsupported_at(tokens, "negated consequent of an implication"));
        }
        if inner.antecedent.is_some() || inner.sequence.is_some() || inner.until.is_some() {
            return Err(self.unsupported_at(
                tokens,
                format!("implication, sequence over cycles or until property `{name}` as the consequent of an implication"),
            ));
        }
        if let Some(clock) = inner.clock {
            self.merge_clock_requirement(
                required,
                Some(ClockRequirement {
                    clock,
                    declaration: id,
                    tokens,
                    consequent: true,
                }),
            )?;
        }
        result.condition = inner.condition;
        result.equivalent = inner.equivalent;
        Ok(result)
    }

    /// Whether a module assertion over `sequence`, led by clock `leading`,
    /// has subsequences clocked differently (16.13). A subsequence clocked as
    /// the sequence around it is that sequence (16.13.1).
    fn multiclocked(
        &mut self,
        assertion: StatementId,
        sequence: SequenceId,
        leading: TimingControlId,
    ) -> bool {
        let mut body = self.sequences[sequence.0].clone();
        let mut clocks = Vec::new();
        let mut changed = false;
        if let Some(antecedent) = &mut body.antecedent {
            changed |= self.same_clocks(antecedent, leading, &mut clocks);
        }
        changed |= self.same_clocks(&mut body.consequent, leading, &mut clocks);
        if changed {
            let id = SequenceId(self.sequences.len());
            self.sequences.push(body);
            if let StatementKind::Assertion {
                header: AssertionHeader::Concurrent { property, .. },
                ..
            } = &mut self.statements[assertion.0].kind
            {
                property.sequence = Some(id);
            }
        }
        !clocks.is_empty()
    }

    /// `tree` with each subsequence clocked as `clock`, the clock around it,
    /// replaced by its sequence; the other clocks into `clocks`, each once.
    /// Whether it replaced any.
    fn same_clocks(
        &self,
        tree: &mut SequenceExpr,
        clock: TimingControlId,
        clocks: &mut Vec<TimingControlId>,
    ) -> bool {
        match tree {
            SequenceExpr::Boolean(_) => false,
            SequenceExpr::Concat { left, right, .. } => {
                let left = left
                    .as_deref_mut()
                    .is_some_and(|left| self.same_clocks(left, clock, clocks));
                self.same_clocks(right, clock, clocks) || left
            }
            SequenceExpr::Or(left, right)
            | SequenceExpr::And(left, right)
            | SequenceExpr::Intersect(left, right) => {
                let left = self.same_clocks(left, clock, clocks);
                self.same_clocks(right, clock, clocks) || left
            }
            SequenceExpr::Throughout { sequence, .. } | SequenceExpr::Repeat { sequence, .. } => {
                self.same_clocks(sequence, clock, clocks)
            }
            SequenceExpr::Clocked {
                clock: inner,
                sequence,
            } => {
                let inner = *inner;
                if self.same_clock(inner, clock) {
                    let mut sequence = std::mem::replace(
                        sequence.as_mut(),
                        SequenceExpr::Boolean(SequenceBoolean {
                            expression: ExprId(0),
                            items: Vec::new(),
                            tokens: TokenRange::default(),
                        }),
                    );
                    self.same_clocks(&mut sequence, clock, clocks);
                    *tree = sequence;
                    return true;
                }
                if !clocks.iter().any(|&known| self.same_clock(known, inner)) {
                    clocks.push(inner);
                }
                self.same_clocks(sequence, inner, clocks)
            }
        }
    }

    /// A property instance can bind different expressions to identically
    /// written clocks, or the same expression to different names (16.13.1).
    fn same_clock(&self, left: TimingControlId, right: TimingControlId) -> bool {
        use TimingControlKind::Event;
        let a = &self.timing_controls[left.0].kind;
        let b = &self.timing_controls[right.0].kind;
        match (a, b) {
            (Event(EventControl::Named(a)), Event(EventControl::Named(b))) => {
                self.same_clock_expr(*a, *b)
            }
            (Event(EventControl::Items(a)), Event(EventControl::Items(b))) => {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| {
                        a.edge == b.edge
                            && self.same_clock_expr(a.expression, b.expression)
                            && match (a.iff, b.iff) {
                                (Some(a), Some(b)) => self.same_clock_expr(a, b),
                                (None, None) => true,
                                _ => false,
                            }
                    })
            }
            _ => a == b,
        }
    }

    /// Compare the bound trees, including substitutions below an operator
    /// such as the index in clk[i]. Child IDs and name locations belong to
    /// separate parses. Walk pairs iteratively like the expression parser.
    fn same_clock_expr(&self, left: ExprId, right: ExprId) -> bool {
        let operand = |mut id: ExprId| loop {
            match self.expressions[id.0].kind {
                ExprKind::Group(inner) => id = inner,
                // The self-determined type wrapper inserted for a non-lvalue
                // property actual is transparent at a clock operand.
                ExprKind::Cast { target, expression }
                    if matches!(self.expressions[target.0].kind, ExprKind::Type(ty)
                        if matches!(self.types[ty.0].kind, DataTypeKind::TypeOf(value)
                            if value == expression)) =>
                {
                    id = expression
                }
                _ => break id,
            }
        };
        let mut pending = vec![(left, right)];
        let mut children = Vec::new();
        while let Some((left, right)) = pending.pop() {
            let (left, right) = (operand(left), operand(right));
            if left == right {
                continue;
            }
            let a = self.expressions[left.0].kind.map_expressions(|id| {
                children.push(id);
                id
            });
            let mut ids = children.iter().copied();
            let b = self.expressions[right.0].kind.map_expressions(|id| {
                let other = ids.next().unwrap_or(id);
                pending.push((other, id));
                other
            });
            children.clear();
            let same = match (&a, &b) {
                (ExprKind::Name(a), ExprKind::Name(b)) => a.value() == b.value(),
                (
                    ExprKind::Member {
                        name: a,
                        separator: x,
                        ..
                    },
                    ExprKind::Member {
                        name: b,
                        separator: y,
                        ..
                    },
                ) => a.value() == b.value() && x == y,
                (ExprKind::Select { dimension: a, .. }, ExprKind::Select { dimension: b, .. }) => {
                    a.kind == b.kind
                }
                (ExprKind::Call { arguments: a, .. }, ExprKind::Call { arguments: b, .. })
                | (
                    ExprKind::Parameterized { arguments: a, .. },
                    ExprKind::Parameterized { arguments: b, .. },
                ) => {
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(a, b)| {
                            a.name.as_ref().map(Name::value) == b.name.as_ref().map(Name::value)
                                && a.value == b.value
                        })
                }
                (ExprKind::Type(a), ExprKind::Type(b)) => {
                    let words = |id: TypeId| {
                        self.tokens
                            .range(self.types[id.0].tokens.range())
                            .filter(|token| !token.is_trivia())
                            .map(|token| token.text)
                    };
                    words(*a).eq(words(*b))
                }
                _ => a == b,
            };
            if !same {
                return false;
            }
        }
        true
    }

    /// A clocked concurrent assertion module item waits for its leading
    /// clock (IEEE 1800-2023 16.14); without one it is left as it is.
    pub(super) fn wrap_module_assertion(&mut self, procedure: ProcedureId) {
        let assertion = self.procedures[procedure.0].body;
        let StatementKind::Assertion {
            header:
                AssertionHeader::Concurrent {
                    property:
                        PropertySpec {
                            clock: Some(leading),
                            sequence,
                            ..
                        },
                    ..
                },
            ..
        } = self.statements[assertion.0].kind
        else {
            return;
        };
        // A multiclocked one waits for each of its clocks itself.
        if sequence.is_some_and(|sequence| self.multiclocked(assertion, sequence, leading)) {
            return;
        }
        let control = leading;
        let mut wrapper = self.statements[assertion.0].clone();
        wrapper.kind = StatementKind::Timing {
            control,
            body: assertion,
        };
        wrapper.label = None;
        let body = StatementId(self.statements.len());
        self.statements.push(wrapper);
        self.procedures[procedure.0].body = body;
        self.procedures[procedure.0].authored_statements = self.body_membership(&[body]);
    }
}
