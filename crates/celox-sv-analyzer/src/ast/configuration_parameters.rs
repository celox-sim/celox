//! Parameter assignments in a configuration (IEEE 1800-2023 33.4.3).
use super::*;
use celox_sv_syntax::{
    Argument, ConfigSelector, Configuration, DimensionKind, ExprId, ExprKind, ParameterKind,
};

/// Empty resets every parameter. A named entry without a value resets only that parameter.
pub(crate) type Assignments = Vec<(String, Option<ConfigurationValue>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConfigurationValue {
    QualifiedParent {
        name: String,
        indices: Vec<ConstExpr>,
        range: Option<selects::ParameterRange>,
        scope: ConfigurationConstants,
    },
    Expression {
        root: ExprId,
        scope: ConfigurationConstants,
    },
}

/// Each expression ID belongs to the configuration file, even when the selected
/// instance is declared in a different file.
#[derive(Clone, Debug)]
pub(crate) struct ConfigurationConstants(Arc<ConfigurationScope>);

#[derive(Debug)]
struct ConfigurationScope {
    syntax: Arc<SyntaxTree>,
    declared: HashSet<String>,
    constants: ConstEnv,
    types: HashMap<String, ExprType>,
    literals: HashMap<String, Expr>,
}

impl PartialEq for ConfigurationConstants {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ConfigurationConstants {}

fn invalid(why: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidConfiguration(why.into())
}

impl ConfigurationConstants {
    pub(crate) fn new(syntax: &Arc<SyntaxTree>, config: &Configuration) -> Converted<Self> {
        let tree = AnalysisContext::unspecialized(syntax);
        let mut session = Session::default();
        let mut declared = HashSet::default();
        let mut parameters = Vec::new();
        for id in &config.localparams {
            let entries = &syntax.declarations().parameter_declaration(*id).parameters;
            for entry in entries {
                let name = normalize_identifier(&entry.name.spelling);
                if !declared.insert(name.clone()) {
                    return Err(invalid(format!(
                        "duplicate configuration localparam `{name}`"
                    )));
                }
                if !matches!(entry.kind, ParameterKind::Value { default: Some(id), .. }
                    if matches!(syntax.declarations().expression(id).kind, ExprKind::Literal(_)))
                {
                    return Err(invalid(format!(
                        "configuration localparam `{name}` requires a literal value"
                    )));
                }
            }
            parameters::parameters_from_native(
                &entries.iter().collect::<Vec<_>>(),
                &tree,
                &mut session,
                &mut parameters,
                true,
                &ConstEnv::default(),
                &TypeAliases::default(),
                &HashMap::default(),
            )?;
        }
        let mut constants = ConstEnv::default();
        let mut types = HashMap::default();
        let mut literals = HashMap::default();
        for parameter in &parameters {
            if !parameters::bind_parameter(
                &tree,
                &mut session,
                &mut constants,
                &mut types,
                &mut literals,
                parameter,
            ) {
                return Err(unsupported(format!(
                    "value of configuration localparam `{}`",
                    parameter.name()
                )));
            }
        }
        Ok(Self(Arc::new(ConfigurationScope {
            syntax: Arc::clone(syntax),
            declared,
            constants,
            types,
            literals,
        })))
    }

    pub(crate) fn assignments(
        &self,
        selector: &ConfigSelector,
        arguments: &[Argument],
    ) -> Converted<Assignments> {
        let mut seen = HashSet::default();
        arguments
            .iter()
            .map(|arg| {
                let name = arg.name.as_ref().ok_or_else(|| {
                    invalid("a configuration parameter assignment must name its parameter")
                })?;
                let name = normalize_identifier(&name.spelling);
                if !seen.insert(name.clone()) {
                    return Err(invalid(format!(
                        "duplicate configuration parameter assignment `{name}`"
                    )));
                }
                Ok((
                    name,
                    arg.value.map(|id| self.value(selector, id)).transpose()?,
                ))
            })
            .collect()
    }

    /// An index in a hierarchical configuration name may refer to literals and
    /// configuration localparams (33.4.3), regardless of the parent's bindings.
    fn path_index(&self, id: ExprId) -> Converted<ConstExpr> {
        let value = self.value(&ConfigSelector::Default, id)?.top_value()?;
        if let Some(name) = unresolved_name(&value) {
            return Err(invalid(format!(
                "configuration path index refers to `{name}` outside the configuration"
            )));
        }
        Ok(value)
    }

    fn value(&self, selector: &ConfigSelector, root: ExprId) -> Converted<ConfigurationValue> {
        let native = self.0.syntax.declarations();
        let root = expression_binding::ungroup(root, native);
        let mut base = root;
        let mut suffix = Vec::new();
        while let ExprKind::Select {
            expression,
            dimension,
        } = &native.expression(base).kind
        {
            suffix.push(&dimension.kind);
            base = expression_binding::ungroup(*expression, native);
        }
        if let ExprKind::Member { separator, .. } = &native.expression(base).kind
            && separator == "."
        {
            let mut path = Vec::new();
            let mut node = base;
            while let ExprKind::Member {
                expression,
                separator,
                name,
            } = &native.expression(node).kind
            {
                if separator != "." {
                    break;
                }
                path.push(normalize_identifier(&name.spelling));
                node = *expression;
            }
            if let ExprKind::Name(name) = &native.expression(node).kind {
                if name.spelling != "$root" {
                    path.push(normalize_identifier(&name.spelling));
                }
                path.reverse();
                if let (Some((parameter, parent)), ConfigSelector::Instance(instance)) =
                    (path.split_last(), selector)
                    && !parent.is_empty()
                    && instance.len() == parent.len() + 1
                    && instance
                        .iter()
                        .zip(parent)
                        .all(|(a, b)| normalize_identifier(&a.spelling) == *b)
                {
                    // A qualified parent parameter bypasses any configuration localparam of its name.
                    let mut indices = Vec::new();
                    let mut range = None;
                    for dimension in suffix.into_iter().rev() {
                        if range.is_some() {
                            return Err(unsupported(
                                "configuration select following a part-select",
                            ));
                        }
                        match dimension {
                            DimensionKind::Index(id) => indices.push(self.path_index(*id)?),
                            DimensionKind::Range { left, right } => {
                                range = Some(selects::ParameterRange::Bounds(
                                    self.path_index(*left)?,
                                    self.path_index(*right)?,
                                ))
                            }
                            DimensionKind::Indexed {
                                base,
                                operator,
                                width,
                            } => {
                                range = Some(selects::ParameterRange::Indexed {
                                    base: self.path_index(*base)?,
                                    width: self.path_index(*width)?,
                                    plus: operator == "+:",
                                })
                            }
                            _ => return Err(unsupported("configuration parameter select")),
                        }
                    }
                    return Ok(ConfigurationValue::QualifiedParent {
                        name: parameter.clone(),
                        indices,
                        range,
                        scope: self.clone(),
                    });
                }
            }
        }
        let mut work = vec![root];
        while let Some(id) = work.pop() {
            let kind = &native.expression(id).kind;
            if let ExprKind::Call { expression, .. } = kind
                && !matches!(&native.expression(*expression).kind, ExprKind::Name(n) if n.spelling.starts_with('$'))
            {
                return Err(invalid(
                    "configuration parameter assignment calls a user-defined function",
                ));
            }
            kind.map_expressions(|child| {
                work.push(child);
                child
            });
        }
        Ok(ConfigurationValue::Expression {
            root,
            scope: self.clone(),
        })
    }
}

impl ConfigurationValue {
    pub(crate) fn top_value(&self) -> Converted<ConstExpr> {
        self.bind(
            &mut Session::default(),
            &ConstEnv::default(),
            &PackedDimensions::default(),
        )
    }

    fn bind(
        &self,
        session: &mut Session,
        parent: &ConstEnv,
        dimensions: &PackedDimensions,
    ) -> Converted<ConstExpr> {
        let (root, scope) = match self {
            Self::QualifiedParent {
                name,
                indices,
                range,
                scope,
            } => {
                if indices.is_empty() && range.is_none() {
                    return Ok(ConstExpr::Ident(name.clone()));
                }
                let tree = AnalysisContext::unspecialized(&scope.0.syntax);
                if !parent.contains_key(&parameters::unbounded_parameter_marker(name)) {
                    return Err(invalid(format!(
                        "configuration select of unresolved parent parameter `{name}`"
                    )));
                }
                let mut context = dimensions.clone();
                context.const_env = parent.to_shared();
                let selects = (indices.len() + usize::from(range.is_some())) as i128;
                if parent
                    .get(&dimensions::parameter_rank_marker(name))
                    .is_some_and(|rank| selects > *rank)
                {
                    return Err(invalid(format!(
                        "configuration select exceeds the rank of parent parameter `{name}`"
                    )));
                }
                // Untyped integral parameters have the ordinary [width-1:0]
                // coordinates of their elaborated value and need no rebasing.
                if let Some(mut shape) = context.get(name).cloned() {
                    for dimension in &mut shape.packed {
                        dimension.normalize_single = true;
                    }
                    context.insert(name.clone(), shape);
                }
                let selected = match range {
                    Some(range) => selects::indexed_parameter_range(
                        &tree,
                        &session.types,
                        name.clone(),
                        indices.clone(),
                        range.clone(),
                        &context,
                    )?,
                    None => selects::indexed_parameter_indices(
                        &tree,
                        &session.types,
                        name.clone(),
                        indices.clone(),
                        &context,
                    )?,
                };
                return expr_to_index_const(&tree, session, selected, &context)
                    .ok_or_else(|| unsupported("select of a qualified configuration parameter"));
            }
            Self::Expression { root, scope } => (root, scope),
        };
        let tree = AnalysisContext::unspecialized(&scope.0.syntax);
        let mut constants = parent.clone();
        let mut variables = dimensions.variables.clone();
        let mut literals = dimensions.parameter_values.clone();
        let mut aliases = dimensions.type_aliases.clone();
        let mut arrays = dimensions.array_parameter_values.clone();
        for name in &scope.0.declared {
            // An inner declaration hides all of the parent's type and range
            // metadata, including dimensions the new declaration lacks.
            for key in parameters::binding_keys(name, parent, 0) {
                constants.remove(&key);
            }
            aliases.remove(name);
            variables.remove(name);
            literals.remove(name);
            arrays.remove(name);
        }
        constants.extend(scope.0.constants.clone());
        literals.extend(scope.0.literals.clone());
        let mut types = parameter_types_from_const_env(parent);
        types.extend(scope.0.types.clone());
        // Expression IDs belong to this configuration's tree. Carry only the
        // parent's named bindings across the source-file boundary.
        let mut context = PackedDimensions::new(variables, &constants, &aliases);
        context.parameter_values = literals.clone();
        context.array_parameter_values = arrays;
        let native = tree.declarations();
        let mut pending = vec![*root];
        while let Some(id) = pending.pop() {
            let kind = &native.expression(id).kind;
            if matches!(kind, ExprKind::Member { separator, .. } if separator == ".") {
                if constant_binding::parameter_member(id, native, &tree).is_some_and(
                    |(name, _, _)| {
                        constants.contains_key(&parameter_members_marker(&name))
                            || context.array_parameter_values.contains_key(&name)
                    },
                ) {
                    continue;
                }
                return Err(invalid(if id == *root {
                    "hierarchical configuration parameter outside the immediate parent"
                } else {
                    "a hierarchical configuration parameter must be the whole expression"
                }));
            }
            kind.map_expressions(|child| {
                pending.push(child);
                child
            });
        }
        let value = constant_binding::value_expression(*root, native, &tree, session, &context)?
            .ok_or_else(|| unsupported("configuration parameter constant expression"))?;
        let value = parameters::substitute_typed_parameter_literals(value, &constants, &types);
        if literals.is_empty() {
            return Ok(value);
        }
        expr_to_index_const(
            &tree,
            session,
            substitute_expr_idents(const_expr_to_expr(value), &literals),
            &context,
        )
        .ok_or_else(|| unsupported("configuration parameter literal"))
    }
}

impl InterfaceLookup<'_> {
    pub(super) fn configuration_assignments(
        &self,
        key: interface_binding::InstanceKey,
        instance: &celox_sv_syntax::Instantiation,
        declarations: &celox_sv_syntax::Declarations,
    ) -> Option<&Assignments> {
        let (plan, parent) = self.configured?;
        if let Some(rule) = plan
            .instance_parameters
            .get(parent)
            .and_then(|t| t.get(&key))
        {
            return rule.as_ref();
        }
        // The token still spells the authored cell after a global cell binding
        // replaces its module name.
        if plan.cell_parameters.is_empty() {
            return None;
        }
        let name = normalize_identifier(declarations.token_slice().at(instance.tokens.start).text);
        let assignments = plan.cell_parameters.get(&name)?;
        crate::source_tree::visible_nested_unit(declarations, &name, instance.tokens)
            .is_none()
            .then_some(assignments)
    }
}

pub(crate) fn unresolved_name(value: &ConstExpr) -> Option<String> {
    let mut names = Vec::new();
    parameters::const_expr_identifiers(value, &mut names);
    names.into_iter().next()
}

pub(super) fn child_values(
    assignments: &Assignments,
    module: &str,
    interfaces: &InterfaceLookup<'_>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    dimensions: &PackedDimensions,
) -> Converted<Vec<ParameterOverride>> {
    let interface = interfaces.get(module);
    let mut values = Vec::with_capacity(assignments.len());
    for (name, value) in assignments {
        if interface.is_some_and(|formals| !formals.parameters.contains(name)) {
            return Err(invalid(format!(
                "unknown configurable parameter `{name}` of `{module}`"
            )));
        }
        let value = value
            .as_ref()
            .map(|value| value.bind(session, env, dimensions))
            .transpose()?;
        let mut bound = ParameterOverride::new(name.clone(), value);
        instances::resolve_override(&mut bound, tree, session, env, dimensions)?;
        if let Some(missing) = bound.value().and_then(unresolved_name) {
            return Err(invalid(format!(
                "configuration parameter `{name}` refers to unresolved parent constant `{missing}`"
            )));
        }
        values.push(bound);
    }
    Ok(values)
}

pub(super) fn apply(
    instance: &mut Instance,
    values: Vec<ParameterOverride>,
    formal_parameters: Option<&ModuleInterface>,
) {
    instance.defparams.get_or_insert_default().configured =
        Some(values.iter().map(|value| value.name.clone()).collect());
    if values.is_empty() {
        // Only parameters of the selected module are reset. Interface port
        // bindings can carry additional parameters through the same IR list.
        let keep = |name: &String| {
            formal_parameters.is_some_and(|interface| !interface.parameters.contains(name))
        };
        instance.parameter_names.retain(keep);
        instance
            .parameter_overrides
            .retain(|parameter| keep(&parameter.name));
    }
    for value in values {
        instance.parameter_names.retain(|n| n != &value.name);
        instance
            .parameter_overrides
            .retain(|v| v.name != value.name);
        if value.value.is_some() {
            instance.parameter_names.push(value.name.clone());
            instance.parameter_overrides.push(value);
        }
    }
}
