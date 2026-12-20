//! Module-scope property instances with untyped expression arguments
//! (IEEE 1800-2023 16.12 and F.4.1.1).
use super::*;
use fxhash::FxHashSet as HashSet;

#[derive(Default)]
pub(super) struct Context {
    templates: HashMap<String, usize>,
}

impl Parser<'_> {
    /// Parameterized declarations are
    /// visible throughout the scope, including before their declaration.
    pub(super) fn property_context(
        &mut self,
        items: &[BodyItemId],
        declarations: &HashMap<String, AssertionDeclarationId>,
    ) -> Result<Context> {
        let mut context = Context::default();
        let resume = self.at;
        let mut pending = items.to_vec();
        while let Some(id) = pending.pop() {
            let item = &self.body_items[id.0];
            match &item.kind {
                BodyItemKind::Region(children) => {
                    pending.extend(children);
                    continue;
                }
                BodyItemKind::Unconverted { category, .. } if category == "property" => {}
                _ => continue,
            }
            let tokens = item.tokens;
            self.at = self.indices.partition_point(|&index| index < tokens.start);
            self.attributes()?;
            if self.eat("property") {
                let name = self.name()?;
                if self.peek() == "("
                    && (declarations.contains_key(name.value())
                        || context
                            .templates
                            .insert(name.value().into(), self.at)
                            .is_some())
                {
                    return Err(self.error_at(
                        tokens,
                        format!("property `{}` declared twice", name.value()),
                    ));
                }
            }
        }
        self.at = resume;
        Ok(context)
    }

    /// The innermost default applies throughout a lexical scope, including
    /// procedures and nested declarations, but never through instantiation
    /// (16.15). Apply it only after expanding explicit disable clauses.
    pub(in crate::parser) fn apply_default_disables(&mut self, items: &[BodyItemId]) -> Result<()> {
        let mut scopes = vec![(items.to_vec(), None, None, false)];
        let mut names = HashMap::default();
        let resume = self.at;
        while let Some((items, unit, inherited, hidden)) = scopes.pop() {
            let mut pending = items.clone();
            let mut local = None;
            while let Some(id) = pending.pop() {
                let item = &self.body_items[id.0];
                match &item.kind {
                    BodyItemKind::Region(children) => {
                        pending.extend(children);
                        continue;
                    }
                    BodyItemKind::Unconverted { category, .. } if category == "default" => {}
                    _ => continue,
                }
                let tokens = item.tokens;
                self.at = self.indices.partition_point(|&index| index < tokens.start);
                self.attributes()?;
                if self.eat("default") && self.eat("disable") {
                    if local.is_some() {
                        return Err(self.error_at(
                            tokens,
                            "duplicate default disable iff (IEEE 1800-2023 16.15)",
                        ));
                    }
                    self.expect("iff")?;
                    let first = self.expressions.len();
                    let disable = self.expression(0)?;
                    self.expect(";")?;
                    // The fresh nodes include lexical references (state and i
                    // in state[i].rst). A member or named argument label is
                    // stored on its parent and is not a separate Name node.
                    let references = self.expressions[first..]
                        .iter()
                        .filter_map(|expr| match &expr.kind {
                            ExprKind::Name(name) => Some(name.value().to_owned()),
                            _ => None,
                        })
                        .collect::<HashSet<_>>();
                    names.insert(disable, references);
                    local = Some(disable);
                }
            }
            let hidden = local.is_none()
                && (hidden
                    || inherited.is_some_and(|id| self.shadows_disable(&items, unit, &names[&id])));
            let disable = local.or(inherited);
            let mut pending: Vec<_> = items.into_iter().map(|id| (id, hidden)).collect();
            while let Some((id, hidden)) = pending.pop() {
                match &self.body_items[id.0].kind {
                    BodyItemKind::Region(children) => {
                        pending.extend(children.iter().map(|&id| (id, hidden)))
                    }
                    BodyItemKind::Block { items, .. } => {
                        scopes.push((items.clone(), None, disable, hidden))
                    }
                    BodyItemKind::Unit(unit) => scopes.push((
                        self.nested_units[unit.0].items.clone(),
                        Some(*unit),
                        disable,
                        hidden,
                    )),
                    BodyItemKind::Conditional {
                        then_body,
                        otherwise,
                        ..
                    } => {
                        pending.push((*then_body, hidden));
                        pending.extend(otherwise.iter().map(|&id| (id, hidden)));
                    }
                    BodyItemKind::Case { arms, .. } => {
                        pending.extend(arms.iter().map(|arm| (arm.body, hidden)))
                    }
                    BodyItemKind::Loop { variable, body, .. } => {
                        let hidden = hidden
                            || disable.is_some_and(|expr| names[&expr].contains(variable.value()));
                        pending.push((*body, hidden));
                    }
                    BodyItemKind::Procedure(procedure) => {
                        let Some(disable) = disable else {
                            continue;
                        };
                        for &id in &self.procedures[procedure.0].authored_statements {
                            let statement = &mut self.statements[id.0];
                            if let StatementKind::Assertion {
                                keyword,
                                header: AssertionHeader::Concurrent { property, .. },
                                ..
                            } = &mut statement.kind
                                && keyword != "expect"
                                && property.disable.is_none()
                            {
                                if hidden {
                                    let tokens = statement.tokens;
                                    return Err(self.unsupported_at(
                                        tokens,
                                        "default disable iff shadowed in a nested scope",
                                    ));
                                }
                                property.disable = Some(disable);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.at = resume;
        Ok(())
    }

    /// Substitute into a fresh parse of the body. Each occurrence of an
    /// instance gets independent expression, clock, delay and repetition
    /// nodes. Only the module's own assertion items use this path, so the
    /// expressions on both sides of the binding have the same lexical scope.
    pub(super) fn property_arguments(
        &mut self,
        outer: PropertySpec,
        context: &Context,
    ) -> Result<PropertySpec> {
        if context.templates.is_empty()
            || outer.sequence.is_some()
            || outer.antecedent.is_some()
            || outer.until.is_some()
            || outer.equivalent.is_some()
        {
            return Ok(outer);
        }
        let mut id = outer.condition;
        while let ExprKind::Group(inner) = self.expressions[id.0].kind {
            id = inner;
        }
        let call = &self.expressions[id.0];
        let tokens = call.tokens;
        let (name, args) = match &call.kind {
            ExprKind::Call {
                expression,
                arguments,
            } => (*expression, arguments.as_slice()),
            _ => (id, &[][..]),
        };
        let ExprKind::Name(name) = &self.expressions[name.0].kind else {
            return Ok(outer);
        };
        let Some(&start) = context.templates.get(name.value()) else {
            return Ok(outer);
        };
        let property = name.value().to_owned();
        let args = args.to_vec();
        let resume = std::mem::replace(&mut self.at, start);
        self.expect("(")?;
        let mut formals = Vec::new();
        let mut positions = HashMap::default();
        if !self.eat(")") {
            loop {
                self.attributes()?;
                if !self.eat("untyped")
                    && self.starts_type()
                    && !matches!(self.nth(1), "," | ")" | "=")
                {
                    return Err(self.unsupported("typed property argument"));
                }
                let name = self.name()?.value().to_owned();
                if positions.insert(name.clone(), formals.len()).is_some() {
                    return Err(
                        self.error_at(tokens, format!("duplicate property formal `{name}`"))
                    );
                }
                // 16.12 adopts 16.8's rule that defaults resolve in the
                // scope containing the declaration. Keep those expressions
                // outside the formal substitution range of the body.
                let default = if self.eat("=") {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                formals.push((name, default));
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        self.expect(";")?;
        let mut actuals = vec![None; formals.len()];
        let mut named = false;
        for (i, arg) in args.into_iter().enumerate() {
            let position = if let Some(name) = arg.name {
                named = true;
                *positions.get(name.value()).ok_or_else(|| {
                    self.error_at(
                        tokens,
                        format!("unknown property argument `{}`", name.value()),
                    )
                })?
            } else if named {
                return Err(self.error_at(tokens, "positional property argument after a named one"));
            } else {
                i
            };
            let slot = actuals
                .get_mut(position)
                .ok_or_else(|| self.error_at(tokens, "too many property arguments"))?;
            if slot.replace(arg.value).is_some() {
                return Err(self.error_at(tokens, "property argument bound twice"));
            }
        }
        let mut substitutions = HashMap::default();
        for ((name, default), actual) in formals.into_iter().zip(actuals) {
            let value = actual.flatten().or(default).ok_or_else(|| {
                self.error_at(tokens, format!("missing property argument `{name}`"))
            })?;
            let mut expr = self.expressions[value.0].clone();
            // Untyped non-lvalues retain their self-determined type in
            // the context of each use (F.4.1.1).
            if !self.variable_lvalue(value)
                && !matches!(&expr.kind, ExprKind::Name(name) if name.spelling == "$")
            {
                let ty = TypeId(self.types.len());
                self.types.push(DataType {
                    kind: DataTypeKind::TypeOf(value),
                    signed: None,
                    packed_dimensions: Vec::new(),
                    tokens: expr.tokens,
                });
                let target = ExprId(self.expressions.len());
                self.expressions.push(Expr {
                    kind: ExprKind::Type(ty),
                    tokens: expr.tokens,
                });
                expr.kind = ExprKind::Cast {
                    target,
                    expression: value,
                };
            }
            substitutions.insert(name, expr);
        }
        let first = self.expressions.len();
        let mut body = self.property_spec(false, Vec::new())?;
        self.eat(";");
        self.expect("endproperty")?;
        if self.eat(":") && self.name()?.value() != property {
            return Err(self.error_at(tokens, "property end label differs from its name"));
        }
        self.at = resume;
        for expression in &mut self.expressions[first..] {
            if let ExprKind::Name(name) = &expression.kind
                && let Some(actual) = substitutions.get(name.value())
            {
                *expression = actual.clone();
            }
        }
        if body.disable.is_some() && (outer.disable.is_some() || outer.negations != 0) {
            return Err(self.error_at(
                tokens,
                "nested disable iff in a property expression (IEEE 1800-2023 16.12.1)",
            ));
        }
        body.clock = body.clock.or(outer.clock);
        body.disable = body.disable.or(outer.disable);
        body.negations += outer.negations;
        Ok(body)
    }
}
