//! Class constraint syntax validation. Constraints retain their opaque class
//! owner. Simple expression blocks also retain their expression nodes.
use super::*;

/// The lexical scope a class declaration or external constraint block sits in:
/// its enclosing design units / packages (empty at `$unit`) and any open outer
/// class declarations, outermost first (IEEE 1800-2023 18.5.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ClassScope {
    pub(super) units: Vec<(UnitKind, String)>,
    pub(super) classes: Vec<String>,
}

impl ClassScope {
    /// Whether an external constraint block at `lexical` with leading scope
    /// prefix `given` names a class declared in `self` and sits in the same
    /// enclosing unit scope (IEEE 1800-2023 18.5.1).
    pub(super) fn matches(&self, lexical: &Self, given: &[String]) -> bool {
        if self.units != lexical.units {
            return false;
        }
        if given.is_empty() {
            return self.classes == lexical.classes;
        }
        let relative = self.classes.len() == lexical.classes.len() + given.len()
            && self.classes.starts_with(&lexical.classes)
            && self.classes[lexical.classes.len()..] == *given;
        let package_qualified = matches!(
            self.units.as_slice(),
            [(UnitKind::Package, package)]
                if given.first().is_some_and(|first| first == package)
                    && self.classes.as_slice() == &given[1..]
        );
        relative || package_qualified
    }

    /// Whether `given` names this class's scope from outside its enclosing
    /// unit (for example `constraint P::C::c` outside `package P`).
    pub(super) fn matches_foreign_scope(&self, given: &[String]) -> bool {
        if given.is_empty() {
            return false;
        }
        if let [(UnitKind::Package, package)] = self.units.as_slice() {
            let mut full = Vec::with_capacity(1 + self.classes.len());
            full.push(package.as_str());
            full.extend(self.classes.iter().map(String::as_str));
            return full.len() >= given.len()
                && full[full.len() - given.len()..]
                    .iter()
                    .zip(given)
                    .all(|(a, b)| *a == b.as_str());
        }
        self.classes.ends_with(given)
    }
}

enum Job {
    Block(bool),
    Expression,
    Set,
    Guard {
        condition: ExprId,
        first: usize,
        start: usize,
        negate: bool,
        has_else: bool,
    },
    Foreach {
        header: ForeachHeader,
        first: usize,
        start: usize,
    },
}

impl Parser<'_> {
    pub(super) fn class_constraint_start(&self) -> bool {
        let mut cursor = self.at;
        let word = |cursor: usize| {
            self.indices
                .get(cursor)
                .map(|index| self.tokens.at(*index).text)
                .unwrap_or("")
        };
        if matches!(word(cursor), "extern" | "pure") {
            cursor += 1;
        }
        if word(cursor) == "static" {
            cursor += 1;
        }
        word(cursor) == "constraint"
    }

    pub(super) fn class_constraint(&mut self) -> Result<()> {
        if let Some(class) = self.class_stack.last_mut() {
            class.has_constraints = true;
        }
        let prototype = self.eat("extern") || self.eat("pure");
        let is_static = self.eat("static");
        self.expect("constraint")?;
        let name = self.name()?;
        if self.class_stack.last().is_some_and(|class| {
            class
                .constraints
                .iter()
                .any(|block| block.name.spelling == name.spelling)
        }) {
            return Err(self.error("duplicate constraint block"));
        }
        if self.eat(";") {
            if let Some(class) = self.class_stack.last_mut() {
                class.constraints.push(ClassConstraint {
                    name,
                    expressions: None,
                    defined: false,
                    is_static,
                });
            }
            return Ok(());
        }
        if prototype {
            return Err(self.error("extern or pure constraint requires a prototype"));
        }
        let expressions = self.constraint_block()?;
        if let Some(class) = self.class_stack.last_mut() {
            class.constraints.push(ClassConstraint {
                name,
                expressions,
                defined: true,
                is_static,
            });
        }
        Ok(())
    }

    /// Whether the tokens at the cursor start an external constraint
    /// block, `constraint C::c { ... }` (18.5.1).
    pub(super) fn external_constraint_start(&self) -> bool {
        if self.peek() != "constraint" {
            return false;
        }
        // A scoped name follows: identifiers and parameter lists joined
        // by `::`, ending at the block.
        let mut offset = 1;
        let mut scoped = false;
        loop {
            match self.nth(offset) {
                "::" => {
                    scoped = true;
                    offset += 1;
                }
                "{" => return scoped,
                "" | ";" => return false,
                _ => offset += 1,
            }
        }
    }

    /// The lexical scope an item at the cursor sits in: its enclosing
    /// design units / packages, then its open outer classes. This is the
    /// scope an external constraint block must share with its class
    /// declaration (18.5.1).
    pub(super) fn lexical_scope(&self, units: Vec<(UnitKind, String)>) -> ClassScope {
        let classes = self
            .class_stack
            .iter()
            .map(|outer| outer.name.spelling.clone())
            .collect();
        ClassScope { units, classes }
    }

    /// Parse an external constraint block and complete the prototype it
    /// names in its finished class declaration (18.5.1).
    pub(super) fn external_constraint(&mut self, lexical_scope: &ClassScope) -> Result<()> {
        self.expect("constraint")?;
        let mut names = vec![self.name()?];
        loop {
            if self.eat("#") {
                self.expect("(")?;
                let mut depth = 1usize;
                while depth > 0 {
                    match self.peek() {
                        "" => return Err(self.error("unterminated parameter list")),
                        "(" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth -= 1,
                        _ => {}
                    }
                    self.at += 1;
                }
            }
            if !self.eat("::") {
                break;
            }
            names.push(self.name()?);
        }
        let (Some(constraint), Some(class)) = (names.pop(), names.pop()) else {
            return Err(self.error("external constraint requires a scoped name"));
        };
        // IEEE 1800-2023 18.5.1 requires the external constraint block to
        // appear in the same enclosing unit scope as the class declaration.
        // A leading scope prefix may name outer classes relative to the
        // lexical scope, or the enclosing package followed by those outer
        // classes.
        let given: Vec<String> = names.iter().map(|name| name.spelling.clone()).collect();
        let expressions = self.constraint_block()?;
        let Some(index) = self
            .classes
            .iter()
            .enumerate()
            .rev()
            .find(|(index, declared)| {
                declared.name.spelling == class.spelling
                    && self.class_scopes[*index].matches(lexical_scope, &given)
            })
            .map(|(index, _)| index)
        else {
            if self.classes.iter().enumerate().any(|(index, declared)| {
                declared.name.spelling == class.spelling
                    && self.class_scopes[index].matches_foreign_scope(&given)
            }) {
                return Err(self.error(
                    "external constraint must appear in the same scope as its class declaration",
                ));
            }
            return Err(self.error("external constraint of an undeclared class"));
        };
        let class = &mut self.classes[index];
        let Some(block) = class
            .constraints
            .iter_mut()
            .find(|block| block.name.spelling == constraint.spelling)
        else {
            return Err(self.error("external constraint without a prototype"));
        };
        if block.defined {
            return Err(self.error("duplicate external constraint block"));
        }
        block.defined = true;
        // A static prototype completed externally stays static (18.5.10).
        block.expressions = expressions;
        Ok(())
    }

    pub(super) fn constraint_block(&mut self) -> Result<Option<Vec<ExprId>>> {
        let mut expressions: Vec<ExprId> = Vec::new();
        // Track preferences through guards and nested loops until their
        // enclosing foreach collects them in statement order.
        let mut preferences = fxhash::FxHashSet::default();
        self.expect("{")?;
        let mut jobs = vec![Job::Block(true)];
        while let Some(job) = jobs.pop() {
            while self.directive()? {}
            match job {
                Job::Block(solve) => {
                    if self.eat("}") {
                        continue;
                    }
                    jobs.push(Job::Block(solve));
                    let start = self.at;
                    if solve && self.eat("solve") {
                        let before = self.constraint_primary_list()?;
                        self.expect("before")?;
                        let after = self.constraint_primary_list()?;
                        self.expect(";")?;
                        expressions
                            .push(self.node(start, ExprKind::SolveBefore { before, after })?);
                    } else {
                        jobs.push(Job::Expression);
                    }
                }
                Job::Set => {
                    if self.eat("{") {
                        jobs.push(Job::Block(false));
                    } else {
                        jobs.push(Job::Expression);
                    }
                }
                Job::Guard {
                    condition,
                    first,
                    start,
                    negate,
                    has_else,
                } => {
                    let guard = if negate {
                        self.node(
                            start,
                            ExprKind::Unary {
                                operator: "!".into(),
                                expression: condition,
                                postfix: false,
                            },
                        )?
                    } else {
                        condition
                    };
                    let body: Vec<_> = expressions.drain(first..).collect();
                    for expression in body {
                        // A guarded `disable soft` discards while the guard
                        // does not hold the body true, that is while its
                        // condition holds (18.5.13.2).
                        if let ExprKind::DisableSoft {
                            variable,
                            condition,
                        } = self.expressions[expression.0].kind
                        {
                            let mut applies = self.node(
                                start,
                                ExprKind::Unary {
                                    operator: "!".into(),
                                    expression: guard,
                                    postfix: false,
                                },
                            )?;
                            if let Some(condition) = condition {
                                applies = self.node(
                                    start,
                                    ExprKind::Binary {
                                        left: applies,
                                        operator: "&&".into(),
                                        right: condition,
                                    },
                                )?;
                            }
                            expressions.push(self.node(
                                start,
                                ExprKind::DisableSoft {
                                    variable,
                                    condition: Some(applies),
                                },
                            )?);
                            continue;
                        }
                        // A guarded soft constraint is a soft constraint of
                        // the guarded expression: discarded, both are true
                        // (18.5.13).
                        let soft = match &self.expressions[expression.0].kind {
                            ExprKind::SoftConstraint { expression } => Some(*expression),
                            _ => None,
                        };
                        let guarded = self.node(
                            start,
                            ExprKind::Binary {
                                left: guard,
                                operator: "||".into(),
                                right: soft.unwrap_or(expression),
                            },
                        )?;
                        let guarded = match soft {
                            Some(_) => self.node(
                                start,
                                ExprKind::SoftConstraint {
                                    expression: guarded,
                                },
                            )?,
                            None => guarded,
                        };
                        if preferences.remove(&expression) {
                            preferences.insert(guarded);
                        }
                        expressions.push(guarded);
                    }
                    if has_else && self.eat("else") {
                        jobs.push(Job::Guard {
                            condition,
                            first: expressions.len(),
                            start,
                            negate: false,
                            has_else: false,
                        });
                        jobs.push(Job::Set);
                    }
                }
                Job::Foreach {
                    header,
                    first,
                    start,
                } => {
                    // A single loop gives all its preferences one declaration
                    // rank. Unrolling it orders iterations before statements
                    // within an iteration (IEEE 1800-2023 18.5.13.1).
                    let (soft, hard): (Vec<_>, Vec<_>) = expressions
                        .drain(first..)
                        .partition(|item| preferences.remove(item));
                    let grouped = if soft.is_empty() {
                        None
                    } else {
                        Some(self.foreach_preferences(start, &soft)?)
                    };
                    for body in hard.into_iter().chain(grouped) {
                        let item = self.node(
                            start,
                            ExprKind::ConstraintForeach {
                                array: header.array,
                                variables: header.variables.clone(),
                                body,
                            },
                        )?;
                        if Some(body) == grouped {
                            preferences.insert(item);
                        }
                        expressions.push(item);
                    }
                }
                Job::Expression => {
                    let start = self.at;
                    if self.eat("if") {
                        self.expect("(")?;
                        let condition = self.expression(0)?;
                        self.expect(")")?;
                        jobs.push(Job::Guard {
                            condition,
                            first: expressions.len(),
                            start,
                            negate: true,
                            has_else: true,
                        });
                        jobs.push(Job::Set);
                    } else if self.eat("foreach") {
                        let header = self.foreach_header()?;
                        jobs.push(Job::Foreach {
                            header,
                            first: expressions.len(),
                            start,
                        });
                        jobs.push(Job::Set);
                    } else if self.eat("disable") {
                        self.expect("soft")?;
                        let variable = self.constraint_primary()?;
                        expressions.push(self.node(
                            start,
                            ExprKind::DisableSoft {
                                variable,
                                condition: None,
                            },
                        )?);
                        self.expect(";")?;
                    } else if self.eat("unique") {
                        let items = self.unique_items()?;
                        expressions.push(self.node(start, ExprKind::Unique(items))?);
                        self.expect(";")?;
                    } else {
                        let soft = self.eat("soft");
                        let mut expression = self.constraint_condition(soft)?;
                        if !soft && self.eat("->") {
                            jobs.push(Job::Guard {
                                condition: expression,
                                first: expressions.len(),
                                start,
                                negate: true,
                                has_else: false,
                            });
                            jobs.push(Job::Set);
                        } else {
                            if self.eat("dist") {
                                let items = self.dist_items()?;
                                expression =
                                    self.node(start, ExprKind::Dist { expression, items })?;
                            }
                            if soft {
                                expression =
                                    self.node(start, ExprKind::SoftConstraint { expression })?;
                                preferences.insert(expression);
                            }
                            expressions.push(expression);
                            self.expect(";")?;
                        }
                    }
                }
            }
        }
        Ok(Some(expressions))
    }

    /// Join the wrappers, keeping each soft expression indivisible. A
    /// balanced tree gives logarithmic depth even for a long loop body.
    fn foreach_preferences(&mut self, start: usize, items: &[ExprId]) -> Result<ExprId> {
        if let [item] = items {
            return Ok(*item);
        }
        let (left, right) = items.split_at(items.len() / 2);
        let left = self.foreach_preferences(start, left)?;
        let right = self.foreach_preferences(start, right)?;
        self.node(
            start,
            ExprKind::Binary {
                left,
                operator: "&&".into(),
                right,
            },
        )
    }

    fn constraint_condition(&mut self, soft: bool) -> Result<ExprId> {
        // Arrows have equal, right-associative precedence (11.4.7). Only a
        // soft expression consumes -> here. Otherwise it introduces a
        // constraint set handled by Job::Guard (18.5.5).
        let start = self.at;
        let mut pending = Vec::new();
        let mut expression = self.expression(2)?;
        while self.peek() == "<->" || (soft && self.peek() == "->") {
            let implies = self.peek() == "->";
            self.at += 1;
            pending.push((expression, implies));
            expression = self.expression(2)?;
        }
        while let Some((mut left, implies)) = pending.pop() {
            // Keep the same !guard || expression representation that
            // constraint guards use, including for soft implications.
            if implies {
                left = self.node(
                    start,
                    ExprKind::Unary {
                        operator: "!".into(),
                        expression: left,
                        postfix: false,
                    },
                )?;
            }
            expression = self.node(
                start,
                ExprKind::Binary {
                    left,
                    operator: if implies { "||" } else { "<->" }.into(),
                    right: expression,
                },
            )?;
        }
        Ok(expression)
    }

    /// The members of a uniqueness constraint `{ item {, item} }`, each a
    /// variable or a slice of an array variable (IEEE 1800-2023 18.5.4).
    fn unique_items(&mut self) -> Result<Vec<Dimension>> {
        self.expect("{")?;
        let mut items = Vec::new();
        loop {
            let start = self.at;
            // A value range is in the grammar of the list, though no member
            // of the group (18.5.4).
            if self.peek() == "[" {
                let dimension = self.dimension()?;
                if !matches!(dimension.kind, DimensionKind::Range { .. }) {
                    return Err(self.error("constraint value range requires two endpoints"));
                }
                items.push(dimension);
            } else {
                let value = self.expression(0)?;
                items.push(Dimension {
                    kind: DimensionKind::Index(value),
                    tokens: self.range(start),
                });
            }
            if self.eat("}") {
                return Ok(items);
            }
            self.expect(",")?;
        }
    }

    /// The items of a distribution `{ item [weight] {, item [weight]} }`
    /// (IEEE 1800-2023 18.5.3).
    fn dist_items(&mut self) -> Result<Vec<DistItem>> {
        self.expect("{")?;
        let mut items = Vec::new();
        loop {
            if self.peek() == "default" {
                return Err(self.unsupported("default distribution weight `default :/`"));
            }
            let item_start = self.at;
            // A range `[low:high]`, either bound `$` (11.4.13).
            let value = if self.eat("[") {
                let left = self.expression(0)?;
                if !self.eat(":") {
                    return Err(
                        self.unsupported("distribution value range other than `[low:high]`")
                    );
                }
                let right = self.expression(0)?;
                self.expect("]")?;
                Dimension {
                    kind: DimensionKind::Range { left, right },
                    tokens: self.range(item_start),
                }
            } else {
                let value = self.expression(0)?;
                Dimension {
                    kind: DimensionKind::Index(value),
                    tokens: self.range(item_start),
                }
            };
            let weight = if self.eat(":=") {
                Some(DistWeight {
                    per_range: false,
                    value: self.expression(0)?,
                })
            } else if self.eat(":/") {
                Some(DistWeight {
                    per_range: true,
                    value: self.expression(0)?,
                })
            } else {
                None
            };
            items.push(DistItem { value, weight });
            if self.eat("}") {
                return Ok(items);
            }
            self.expect(",")?;
        }
    }

    fn constraint_primary_list(&mut self) -> Result<Vec<ExprId>> {
        let mut primaries = vec![self.constraint_primary()?];
        while self.eat(",") {
            primaries.push(self.constraint_primary()?);
        }
        Ok(primaries)
    }

    fn constraint_primary(&mut self) -> Result<ExprId> {
        let primary = self.expression(14)?;
        let mut id = primary;
        // Parentheses follow only an array method such as `size()`
        // (Syntax 18-8).
        if let ExprKind::Call {
            expression,
            arguments,
        } = &self.expressions[id.0].kind
            && arguments.is_empty()
            && matches!(&self.expressions[expression.0].kind, ExprKind::Member { name, .. } if name.spelling == "size")
        {
            id = *expression;
        }
        let mut receiver = false;
        loop {
            match &self.expressions[id.0].kind {
                ExprKind::Member { expression, .. }
                | ExprKind::Select { expression, .. }
                | ExprKind::Parameterized { expression, .. } => {
                    receiver = true;
                    id = *expression;
                }
                ExprKind::Name(name)
                    if !self.reserved_word(&name.spelling)
                        || receiver && matches!(name.spelling.as_str(), "this" | "super") =>
                {
                    return Ok(primary);
                }
                _ => return Err(self.error("expected a constraint variable reference")),
            }
        }
    }
}
