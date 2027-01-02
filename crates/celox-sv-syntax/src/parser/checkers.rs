//! Static checker instances (IEEE 1800-2023 17.2, 17.3, F.4.2).
//! Checker inputs are property arguments: bind the actual expression in the
//! instance scope and substitute its typed syntax into each assertion. This
//! keeps the assertion's sampling region and its action block's live reads.
use super::*;
use fxhash::FxHashMap as Map;

#[derive(Clone, Copy)]
pub(super) enum FormalType {
    Untyped,
    Event,
    Data(TypeId),
    Other,
}
#[derive(Clone)]
pub(super) struct Formal {
    pub name: Name,
    pub ty: FormalType,
    pub output: bool,
    pub array: bool,
    pub default: bool,
}
#[derive(Clone)]
pub(super) struct Header {
    pub name: Name,
    pub ports: Vec<Formal>,
    pub tokens: TokenRange,
}
#[derive(Clone)]
struct Definition {
    header: Header,
    items: Vec<BodyItemId>,
    local: bool,
    body: TokenRange,
}
struct Bindings {
    data: Map<String, ExprId>,
    events: Map<String, (TimingEdge, ExprId)>,
    local: bool,
}
impl Parser<'_> {
    pub(super) fn concurrent_checker_item(&self, offset: usize) -> bool {
        matches!(self.nth(offset), "assert" | "cover" | "assume")
            && self.nth(offset + 1) == "property"
    }
    /// A bare clocking event names a package-scoped or hierarchical
    /// identifier. Only intermediate hierarchy components take indices
    /// (A.6.5, A.9.3).
    fn clocking_identifier(&self, mut id: ExprId) -> bool {
        let leaf = id;
        loop {
            match &self.expressions[id.0].kind {
                ExprKind::Name(name) => {
                    return !self.reserved_word(&name.spelling)
                        || (id != leaf && matches!(name.spelling.as_str(), "$root" | "$unit"));
                }
                ExprKind::Member {
                    expression,
                    separator,
                    ..
                } if separator == "::" => {
                    return id == leaf
                        && matches!(self.expressions[expression.0].kind, ExprKind::Name(_));
                }
                ExprKind::Member { expression, .. } => id = *expression,
                ExprKind::Select {
                    expression,
                    dimension,
                } if id != leaf && matches!(dimension.kind, DimensionKind::Index(_)) => {
                    id = *expression
                }
                _ => return false,
            }
        }
    }

    pub(super) fn checker_actual(&mut self) -> Result<ExprId> {
        // A checker connection can be a clocked property or sequence
        // (IEEE 1800-2023 17.3, 16.12, 16.7). Only the syntax-only parser
        // discards the connection and can use the final condition as its ID.
        if self.peek() == "@" {
            if !self.syntax_only {
                return Err(self.unsupported("clocked checker actual"));
            }
            let actual = self.property_spec(false, Vec::new())?;
            let clock = &self.timing_controls[actual.clock.expect("leading clocking event").0];
            match clock.kind {
                TimingControlKind::Event(EventControl::Items(_)) => {}
                TimingControlKind::Event(EventControl::Named(id))
                    if self.clocking_identifier(id) => {}
                _ => return Err(self.error_at(clock.tokens, "expected a clocking event")),
            }
            // A property_actual_arg takes a property_expr, not a property_spec.
            if let Some(disable) = actual.disable {
                return Err(self.error_at(
                    self.expressions[disable.0].tokens,
                    "`disable iff` is not allowed in a checker actual",
                ));
            }
            return Ok(actual.condition);
        }
        let edge = if self.eat("posedge") {
            Some(TimingEdge::Pos)
        } else if self.eat("negedge") {
            Some(TimingEdge::Neg)
        } else {
            None
        };
        let expression = self.expression(0)?;
        if let Some(edge) = edge {
            self.checker_edges.insert(expression, edge);
        }
        Ok(expression)
    }
    fn checker_definition(&self, item: BodyItemId, local: bool) -> Option<Definition> {
        let item = &self.body_items[item.0];
        let BodyItemKind::Unconverted { category, items } = &item.kind else {
            return None;
        };
        if category != "checker" {
            return None;
        }
        let header = self
            .checker_headers
            .iter()
            .find(|h| item.tokens.start <= h.tokens.start && h.tokens.end <= item.tokens.end)?;
        Some(Definition {
            header: header.clone(),
            items: items.clone(),
            body: item.tokens,
            local,
        })
    }
    pub(super) fn expand_checkers(&mut self, units: &mut [Unit]) -> Result<()> {
        if self.checker_headers.is_empty() && self.checker_edges.is_empty() {
            return Ok(());
        }
        let globals: Map<_, _> = self
            .source_items
            .iter()
            .filter_map(|i| match i.kind {
                SourceItemKind::Declaration(id) => self.checker_definition(id, false),
                _ => None,
            })
            .map(|d| (d.header.name.value().to_owned(), d))
            .collect();
        for unit in units.iter_mut().filter(|u| u.kind == UnitKind::Module) {
            let mut visible = globals.clone();
            for id in &unit.items {
                if let Some(d) = self.checker_definition(*id, true) {
                    visible.insert(d.header.name.value().to_owned(), d);
                }
            }
            let mut candidate_items = Vec::new();
            let mut walk = unit.items.clone();
            walk.reverse();
            while let Some(item) = walk.pop() {
                match &self.body_items[item.0].kind {
                    BodyItemKind::Instance(_) => candidate_items.push(item),
                    BodyItemKind::Region(children)
                    | BodyItemKind::Block {
                        items: children, ..
                    } => {
                        walk.extend(children.iter().rev().copied());
                    }
                    BodyItemKind::Conditional {
                        then_body,
                        otherwise,
                        ..
                    } => {
                        if let Some(other) = otherwise {
                            walk.push(*other);
                        }
                        walk.push(*then_body);
                    }
                    BodyItemKind::Case { arms, .. } => {
                        walk.extend(arms.iter().rev().map(|arm| arm.body));
                    }
                    BodyItemKind::Loop { body, .. } => walk.push(*body),
                    _ => {}
                }
            }
            for item in candidate_items {
                let BodyItemKind::Instance(id) = self.body_items[item.0].kind else {
                    continue;
                };
                let call = self.instantiations[id.0].clone();
                let Some(decl) = visible.get(call.name.value()) else {
                    continue;
                };
                if call.parameters.is_some()
                    || call.instances.len() != 1
                    || !call.instances[0].dimensions.is_empty()
                {
                    return Err(self.unsupported_at(
                        call.tokens,
                        "parameterized, array, or multiple checker instances in one statement",
                    ));
                }
                // Unconverted compilation-unit declarations retain some body
                // items as raw syntax. Never instantiate a partially captured
                // checker by silently dropping those items.
                let mut at = decl.header.tokens.end;
                for &child in &decl.items {
                    let child = self.body_items[child.0].tokens;
                    if self
                        .tokens
                        .range(at..child.start)
                        .any(|t| !t.is_trivia() && t.text != ";")
                    {
                        return Err(
                            self.unsupported_at(decl.body, "unconverted item in a static checker")
                        );
                    }
                    at = child.end;
                }
                if self
                    .tokens
                    .range(at..decl.body.end)
                    .find(|t| !t.is_trivia() && t.text != ";")
                    .is_none_or(|token| token.text != "endchecker")
                {
                    return Err(
                        self.unsupported_at(decl.body, "unconverted item in a static checker")
                    );
                }
                let instance = &call.instances[0];
                let binding = self.checker_bindings(decl, instance)?;
                let mut items = Vec::new();
                for &id in &decl.items {
                    items.push(self.expand_checker_item(id, instance, &binding, unit)?);
                }
                unit.instantiations.retain(|existing| *existing != id);
                self.body_items[item.0].kind = BodyItemKind::CheckerInstance {
                    call: id,
                    name: instance.name.clone(),
                    items,
                };
            }
        }
        if let Some((id, _)) = self.checker_edges.iter().next() {
            return Err(self.unsupported_at(
                self.expressions[id.0].tokens,
                "edge actual outside a supported static checker instance",
            ));
        }
        Ok(())
    }

    fn expand_checker_item(
        &mut self,
        id: BodyItemId,
        instance: &InstanceDeclarator,
        binding: &Bindings,
        unit: &mut Unit,
    ) -> Result<BodyItemId> {
        let item = self.body_items[id.0].clone();
        let kind = match item.kind {
            BodyItemKind::Procedure(source) => {
                let source = self.procedures[source.0].body;
                let statement = self.checker_assertion(source, binding)?;
                let procedure = ProcedureId(self.procedures.len());
                self.procedures.push(Procedure {
                    kind: ProcedureKind::Always,
                    body: statement,
                    authored_statements: self.body_membership(&[statement]),
                    tokens: instance.tokens,
                });
                self.wrap_module_assertion(procedure);
                unit.procedures.push(procedure);
                BodyItemKind::Procedure(procedure)
            }
            BodyItemKind::ElaborationTask(task) => {
                let mut arguments = Vec::with_capacity(task.arguments.len());
                for arg in task.arguments {
                    arguments.push(match arg {
                        Some(expr) => Some(self.checker_expr(expr, binding)?),
                        None => None,
                    });
                }
                BodyItemKind::ElaborationTask(ElaborationTask {
                    kind: task.kind,
                    has_parens: task.has_parens,
                    arguments,
                    site_tokens: task.site_tokens,
                })
            }
            BodyItemKind::Region(children) => {
                let mut mapped = Vec::with_capacity(children.len());
                for child in children {
                    mapped.push(self.expand_checker_item(child, instance, binding, unit)?);
                }
                BodyItemKind::Region(mapped)
            }
            BodyItemKind::Block {
                leading_label,
                label,
                end_label,
                items: children,
            } => {
                let mut mapped = Vec::with_capacity(children.len());
                for child in children {
                    mapped.push(self.expand_checker_item(child, instance, binding, unit)?);
                }
                BodyItemKind::Block {
                    leading_label,
                    label,
                    end_label,
                    items: mapped,
                }
            }
            BodyItemKind::Conditional {
                condition,
                then_body,
                otherwise,
            } => {
                let condition = self.checker_expr(condition, binding)?;
                let then_body = self.expand_checker_item(then_body, instance, binding, unit)?;
                let otherwise = match otherwise {
                    Some(other) => Some(self.expand_checker_item(other, instance, binding, unit)?),
                    None => None,
                };
                BodyItemKind::Conditional {
                    condition,
                    then_body,
                    otherwise,
                }
            }
            BodyItemKind::Case { selector, arms } => {
                let selector = self.checker_expr(selector, binding)?;
                let mut mapped_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut labels = Vec::with_capacity(arm.labels.len());
                    for label in arm.labels {
                        labels.push(self.checker_expr(label, binding)?);
                    }
                    let body = self.expand_checker_item(arm.body, instance, binding, unit)?;
                    mapped_arms.push(GenerateCaseArm {
                        labels,
                        colon: arm.colon,
                        body,
                    });
                }
                BodyItemKind::Case {
                    selector,
                    arms: mapped_arms,
                }
            }
            _ => {
                return Err(self.unsupported_at(
                    item.tokens,
                    "checker item other than a static concurrent assertion or elaboration system task",
                ));
            }
        };
        let child = BodyItemId(self.body_items.len());
        self.body_items.push(BodyItem {
            kind,
            tokens: instance.tokens,
        });
        Ok(child)
    }
    fn checker_bindings(
        &mut self,
        decl: &Definition,
        instance: &InstanceDeclarator,
    ) -> Result<Bindings> {
        let mut actuals = Map::default();
        for (i, connection) in instance.connections.iter().enumerate() {
            let (name, value) = match &connection.kind {
                InstanceConnectionKind::Ordered(Some(value)) => {
                    let Some(formal) = decl.header.ports.get(i) else {
                        return Err(self.error_at(connection.tokens, "too many checker arguments"));
                    };
                    (formal.name.value(), *value)
                }
                InstanceConnectionKind::Named {
                    name,
                    value: ConnectionValue::Expression(value),
                } => (name.value(), *value),
                _ => {
                    return Err(self.unsupported_at(
                        connection.tokens,
                        "implicit, omitted or wildcard checker arguments",
                    ));
                }
            };
            if !decl.header.ports.iter().any(|p| p.name.value() == name)
                || actuals.insert(name.to_owned(), value).is_some()
            {
                return Err(self.error_at(
                    connection.tokens,
                    format!("unknown or repeated checker argument `{name}`"),
                ));
            }
        }
        let mut binding = Bindings {
            data: Map::default(),
            events: Map::default(),
            local: decl.local,
        };
        for formal in &decl.header.ports {
            let name = formal.name.value();
            if formal.array
                || formal.output
                || formal.default
                || matches!(formal.ty, FormalType::Other)
            {
                return Err(self.unsupported_at(
                    decl.header.tokens,
                    "checker formal other than a required scalar input data or event argument",
                ));
            }
            let Some(value) = actuals.remove(name) else {
                return Err(self.error_at(
                    instance.tokens,
                    format!("missing checker argument `{name}`"),
                ));
            };
            let edge = self.checker_edges.remove(&value);
            if matches!(formal.ty, FormalType::Event) {
                binding
                    .events
                    .insert(name.into(), (edge.unwrap_or(TimingEdge::Any), value));
            } else {
                if edge.is_some() {
                    return Err(self.error_at(
                        instance.tokens,
                        "an edge actual requires an event checker formal",
                    ));
                }
                let tokens = self.expressions[value.0].tokens;
                let ty = match formal.ty {
                    FormalType::Data(id) => {
                        let ty = &self.types[id.0];
                        if !decl.local
                            && ty.packed_dimensions.iter().any(|dimension| {
                                self.tokens
                                    .range(dimension.tokens.range())
                                    .any(|token| token.identifier().is_some())
                            })
                        {
                            return Err(self.unsupported_at(
                                ty.tokens,
                                "nonliteral bound in a compilation-unit checker input type",
                            ));
                        }
                        let DataTypeKind::Builtin(kind) = &ty.kind else {
                            return Err(self.unsupported_at(
                                ty.tokens,
                                "named or aggregate checker input type",
                            ));
                        };
                        if !matches!(
                            kind.as_str(),
                            "bit"
                                | "logic"
                                | "reg"
                                | "byte"
                                | "shortint"
                                | "int"
                                | "longint"
                                | "integer"
                                | "time"
                        ) {
                            return Err(
                                self.unsupported_at(ty.tokens, "non-integral checker input type")
                            );
                        }
                        Some(id)
                    }
                    FormalType::Untyped if !self.variable_lvalue(value) => {
                        // A non-lvalue actual for an untyped formal keeps its
                        // self-determined type under substitution (F.4.2.1).
                        let id = TypeId(self.types.len());
                        self.types.push(DataType {
                            kind: DataTypeKind::TypeOf(value),
                            signed: None,
                            packed_dimensions: Vec::new(),
                            tokens,
                        });
                        Some(id)
                    }
                    _ => None,
                };
                let actual = if let Some(ty) = ty {
                    let target = ExprId(self.expressions.len());
                    self.expressions.push(Expr {
                        kind: ExprKind::Type(ty),
                        tokens: self.types[ty.0].tokens,
                    });
                    let id = ExprId(self.expressions.len());
                    self.expressions.push(Expr {
                        kind: ExprKind::Cast {
                            target,
                            expression: value,
                        },
                        tokens,
                    });
                    id
                } else {
                    value
                };
                binding.data.insert(name.into(), actual);
            }
        }
        Ok(binding)
    }
    fn checker_expr(&mut self, root: ExprId, b: &Bindings) -> Result<ExprId> {
        #[derive(Clone, Copy)]
        enum Part {
            Expr(ExprId),
            Type(TypeId),
        }
        let mut pending = vec![(Part::Expr(root), false)];
        let mut mapped = Map::default();
        let mut types = Map::default();
        while let Some((part, finish)) = pending.pop() {
            let id = match part {
                Part::Expr(id) if !mapped.contains_key(&id) => id,
                Part::Type(id) if !types.contains_key(&id) => {
                    let ty = &self.types[id.0];
                    if finish {
                        let copy = ty.map_parts(&mut |id| mapped[&id], &mut |id| types[&id]);
                        let result = TypeId(self.types.len());
                        self.types.push(copy);
                        types.insert(id, result);
                    } else {
                        pending.push((part, true));
                        let mut nested = Vec::new();
                        ty.map_parts(
                            &mut |child| {
                                pending.push((Part::Expr(child), false));
                                child
                            },
                            &mut |child| {
                                nested.push((Part::Type(child), false));
                                child
                            },
                        );
                        pending.extend(nested);
                    }
                    continue;
                }
                _ => continue,
            };
            let expr = self.expressions[id.0].clone();
            if matches!(&expr.kind, ExprKind::Unary {operator,..} if matches!(operator.as_str(),"++"|"--") )
            {
                return Err(self.error_at(
                    expr.tokens,
                    "a checker input expression cannot modify its operands (IEEE 1800-2023 17.2)",
                ));
            }
            // The enclosing scope's dynamic members and elements cannot be
            // referenced in the checker declaration (17.2). An actual bound
            // to a formal has already been resolved in the instance scope.
            if let ExprKind::Member { expression, .. } | ExprKind::Select { expression, .. } =
                &expr.kind
                && let ExprKind::Name(name) = &self.expressions[expression.0].kind
                && !b.data.contains_key(name.value())
            {
                return Err(self.unsupported_at(
                    expr.tokens,
                    "selecting a member or element of an enclosing declaration in a checker",
                ));
            }
            if let ExprKind::Name(name) = &expr.kind {
                if let Some(value) = b.data.get(name.value()) {
                    mapped.insert(id, *value);
                    continue;
                }
                if b.events.contains_key(name.value()) {
                    return Err(self.unsupported_at(
                        expr.tokens,
                        "checker event formal used as a data expression",
                    ));
                }
                if !b.local && !name.value().starts_with('$') {
                    return Err(self.unsupported_at(
                        expr.tokens,
                        format!(
                            "non-formal identifier `{}` in a compilation-unit checker",
                            name.value()
                        ),
                    ));
                }
            }
            if !finish {
                pending.push((part, true));
                if let ExprKind::Type(ty) = expr.kind {
                    pending.push((Part::Type(ty), false));
                }
                expr.kind.map_expressions(|child| {
                    pending.push((Part::Expr(child), false));
                    child
                });
            } else {
                let kind = match expr.kind {
                    ExprKind::Type(ty) => ExprKind::Type(types[&ty]),
                    kind => kind.map_expressions(|child| mapped[&child]),
                };
                let result = ExprId(self.expressions.len());
                self.expressions.push(Expr {
                    kind,
                    tokens: expr.tokens,
                });
                mapped.insert(id, result);
            }
        }
        Ok(mapped[&root])
    }
    fn checker_clock(&mut self, clock: TimingControlId, b: &Bindings) -> Result<TimingControlId> {
        let source = self.timing_controls[clock.0].clone();
        let mut items = match source.kind {
            TimingControlKind::Event(EventControl::Items(items)) => items,
            TimingControlKind::Event(EventControl::Named(expression)) => vec![EventItem {
                edge: TimingEdge::Any,
                expression,
                iff: None,
                tokens: source.tokens,
            }],
            _ => {
                return Err(self
                    .unsupported_at(source.tokens, "checker assertion without an explicit clock"));
            }
        };
        for item in &mut items {
            let mut expression = item.expression;
            while let ExprKind::Group(inner) = self.expressions[expression.0].kind {
                expression = inner;
            }
            let event = match &self.expressions[expression.0].kind {
                ExprKind::Name(n) => b.events.get(n.value()).copied(),
                _ => None,
            };
            if let Some((edge, expression)) = event {
                if item.edge != TimingEdge::Any {
                    return Err(
                        self.error_at(item.tokens, "edge qualifier on a checker event formal")
                    );
                }
                item.edge = edge;
                item.expression = expression;
            } else {
                item.expression = self.checker_expr(item.expression, b)?;
            }
            item.iff = item.iff.map(|x| self.checker_expr(x, b)).transpose()?;
        }
        let id = TimingControlId(self.timing_controls.len());
        self.timing_controls.push(TimingControl {
            kind: TimingControlKind::Event(EventControl::Items(items)),
            tokens: source.tokens,
        });
        Ok(id)
    }
    fn checker_assertion(&mut self, source: StatementId, b: &Bindings) -> Result<StatementId> {
        let mut stmt = self.statements[source.0].clone();
        let StatementKind::Assertion {
            header: AssertionHeader::Concurrent { property, .. },
            success,
            failure,
            ..
        } = &mut stmt.kind
        else {
            return Err(self.unsupported_at(
                stmt.tokens,
                "checker item other than a static concurrent assertion",
            ));
        };
        let Some(clock) = property.clock else {
            return Err(
                self.unsupported_at(stmt.tokens, "checker assertion without an explicit clock")
            );
        };
        if property.sequence.is_some() || property.until.is_some() {
            return Err(self.unsupported_at(
                stmt.tokens,
                "temporal sequences or until properties in a checker",
            ));
        }
        property.clock = Some(self.checker_clock(clock, b)?);
        property.condition = self.checker_expr(property.condition, b)?;
        property.antecedent = property
            .antecedent
            .map(|x| self.checker_expr(x, b))
            .transpose()?;
        property.disable = property
            .disable
            .map(|x| self.checker_expr(x, b))
            .transpose()?;
        property.equivalent = property
            .equivalent
            .map(|x| self.checker_expr(x, b))
            .transpose()?;
        for action in [success, failure].into_iter().flatten() {
            let mut body = self.statements[action.0].clone();
            body.kind = match body.kind {
                StatementKind::Empty => StatementKind::Empty,
                StatementKind::Expression(id)
                    if matches!(&self.expressions[id.0].kind,
                    ExprKind::Call {expression,..} if matches!(&self.expressions[expression.0].kind, ExprKind::Name(name)
                        if matches!(name.value(),"$display"|"$write"|"$info"|"$warning"|"$error"|"$fatal"))) =>
                {
                    StatementKind::Expression(self.checker_expr(id, b)?)
                }
                _ => return Err(self.unsupported_at(
                    body.tokens,
                    "checker assertion action other than an empty statement or a reporting call",
                )),
            };
            *action = StatementId(self.statements.len());
            self.statements.push(body);
        }
        let id = StatementId(self.statements.len());
        self.statements.push(stmt);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_actual_belongs_to_a_checker_declaration_in_scope() {
        let code = "module Child(input bit a); endmodule module Top(input bit clk);
            Child c(posedge clk); endmodule";
        let error = Declarations::parse(code, Path::new("checker.sv")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("edge actual outside a supported static checker instance")
        );
    }

    #[test]
    fn static_checker_diagnoses_unsupported_modeling_and_arguments() {
        for (ports, body, actual, expected) in [
            (
                "event c, output bit v",
                "assert property (@c 1);",
                "posedge clk, v",
                "required scalar input",
            ),
            (
                "event c, bit v",
                "assert property (@c v);",
                "posedge clk",
                "missing checker argument",
            ),
            (
                "event c",
                "always_comb v=1;",
                "posedge clk",
                "unconverted item",
            ),
            (
                "event c",
                "assert property (@c v);",
                "posedge clk",
                "non-formal identifier",
            ),
            (
                "event c, bit v",
                "assert property (@c v) v++;",
                "posedge clk, v",
                "checker assertion action",
            ),
            (
                "input v",
                "assert property (@(posedge v) 1);",
                "clk",
                "direction requires a formal type",
            ),
        ] {
            let code = format!(
                "checker C({ports}); {body} endchecker module Top(input logic clk, v); C ck({actual}); endmodule"
            );
            let error = Declarations::parse(&code, Path::new("checker.sv")).unwrap_err();
            assert!(error.to_string().contains(expected), "{code}: {error}");
        }
    }
}
