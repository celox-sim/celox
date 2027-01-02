//! Native generate control and scope worklist.
use super::*;
use celox_sv_syntax::{BodyItemId, BodyItemKind, ExprKind, ForStep};
use std::sync::Arc;
/// The index of a scope's count of the generate constructs it has seen so
/// far, which numbers its unnamed blocks (IEEE 1800-2023 27.6), in the
/// counts of an elaboration.
type Ordinal = usize;
struct ScopeCounter {
    ordinal: usize,
    explicit_names: Arc<HashSet<String>>,
}
#[derive(Clone)]
struct GenerateOrdinal {
    number: usize,
    explicit_names: Arc<HashSet<String>>,
}
enum Job {
    ExitScope,
    Item {
        id: BodyItemId,
        scope: Arc<Scope>,
        ordinal: Ordinal,
    },
    Block {
        id: BodyItemId,
        parent: Arc<Scope>,
        ordinal: GenerateOrdinal,
        index: Option<(String, i128)>,
    },
    Loop {
        id: BodyItemId,
        parent: Arc<Scope>,
        ordinal: GenerateOrdinal,
        value: i128,
        control: LoopControl,
    },
    Update {
        id: BodyItemId,
        iteration: Arc<Scope>,
        ordinal: GenerateOrdinal,
        value: i128,
        control: LoopControl,
    },
}
fn mismatch() -> AnalyzerError {
    AnalyzerError::Parse("invalid native generate membership".into())
}
fn children(id: BodyItemId, native: &celox_sv_syntax::Declarations) -> Vec<BodyItemId> {
    match &native.body_item(id).kind {
        BodyItemKind::Region(items)
        | BodyItemKind::Block { items, .. }
        | BodyItemKind::CheckerInstance { items, .. }
        | BodyItemKind::Unconverted { items, .. } => items.clone(),
        BodyItemKind::Conditional {
            then_body,
            otherwise,
            ..
        } => std::iter::once(*then_body).chain(*otherwise).collect(),
        BodyItemKind::Case { arms, .. } => arms.iter().map(|arm| arm.body).collect(),
        BodyItemKind::Loop { body, .. } => vec![*body],
        _ => Vec::new(),
    }
}
fn contains_control(root: BodyItemId, native: &celox_sv_syntax::Declarations) -> bool {
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if matches!(
            native.body_item(id).kind,
            BodyItemKind::Conditional { .. }
                | BodyItemKind::Case { .. }
                | BodyItemKind::Loop { .. }
                | BodyItemKind::Region(_)
        ) {
            return true;
        }
        pending.extend(children(id, native));
    }
    false
}
pub(super) fn needs_functions(tree: &AnalysisContext<'_>) -> Converted<bool> {
    let native = tree.declarations();
    let mut pending = tree.body_membership()?;
    let mut seen = HashSet::default();
    let mut expressions = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(mismatch());
        }
        match &native.body_item(id).kind {
            BodyItemKind::Conditional { condition, .. } => expressions.push(*condition),
            BodyItemKind::Case { selector, arms } => {
                expressions.push(*selector);
                expressions.extend(arms.iter().flat_map(|arm| arm.labels.iter().copied()));
            }
            BodyItemKind::Loop {
                initial,
                condition,
                step,
                ..
            } => {
                expressions.extend([*initial, *condition]);
                expressions.push(match step {
                    ForStep::Expression(id) => *id,
                    ForStep::Assignment { right, .. } => *right,
                });
            }
            _ => {}
        }
        pending.extend(children(id, native));
    }
    let mut seen = HashSet::default();
    while let Some(id) = expressions.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let ExprKind::Call { expression, .. } = native.expression(id).kind
            && !matches!(&native.expression(expression_binding::ungroup(expression, native)).kind, ExprKind::Name(name) if name.spelling.starts_with('$'))
        {
            return Ok(true);
        }
        expressions.extend(parameters::skipped::children(id, native));
    }
    Ok(false)
}
struct Context<'b> {
    outer: Cow<'b, TypeAliases>,
    /// The constant functions outside the block, if its imports rebind some.
    outer_functions: Option<const_functions::ConstantFunctions>,
}
struct Contexts<'b>(Vec<Context<'b>>);
impl<'a, 'b> Elaborator<'a, 'b> {
    /// Leave the generate block that `context` entered.
    fn leave(&mut self, context: Context<'b>) {
        self.aliases = context.outer;
        if let Some(functions) = context.outer_functions {
            self.tree.functions = functions;
        }
    }

    pub(super) fn elaborate_root(
        &mut self,
        scope: Scope,
        literal_use: LiteralUse,
    ) -> Result<(), AnalyzerError> {
        let ids = self.tree.body_membership()?;
        let mut pending = ids.clone();
        let mut seen = HashSet::default();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                return Err(mismatch());
            }
            let native = self.tree.declarations();
            let owner = native.body_item(id).tokens;
            let nested = children(id, native);
            if nested.iter().any(|child| {
                let range = native.body_item(*child).tokens;
                range.start < owner.start || range.end > owner.end
            }) {
                return Err(mismatch());
            }
            // A block directly in a generate-item list has no controlling
            // construct (27.3, A.4.2). Diagnose each authored block once,
            // before a loop can replicate it or an inactive arm hide it.
            if matches!(
                native.body_item(id).kind,
                BodyItemKind::Region(_) | BodyItemKind::Block { .. }
            ) {
                for &child in &nested {
                    let block = native.body_item(child);
                    if matches!(block.kind, BodyItemKind::Block { .. }) {
                        let start = block.tokens.start;
                        let tokens = celox_sv_syntax::TokenRange {
                            start,
                            end: start + 1,
                        };
                        warnings::append(
                            &mut self.session.diagnostics,
                            [warnings::AnalyzerWarning::StandaloneGenerateBlock {
                                site: procedural::source_span(tokens, self.tree.syntax_tree),
                            }],
                        );
                    }
                }
            }
            pending.extend(nested);
        }
        let scope = Arc::new(scope);
        let root_unit = self.tree.root_unit().ok();
        let root_items = root_unit.map_or(ids.as_slice(), |unit| unit.items.as_slice());
        let root_names = Arc::new(collect_scope_names(
            self.tree.declarations(),
            root_unit,
            root_items,
        ));
        let mut ordinals = vec![ScopeCounter {
            ordinal: 0,
            explicit_names: root_names,
        }];
        let ordinal = 0;
        let mut jobs = ids
            .into_iter()
            .rev()
            .filter(|id| {
                !matches!(literal_use, LiteralUse::RootSubroutines)
                    || !contains_control(*id, self.tree.declarations())
            })
            .map(|id| Job::Item {
                id,
                scope: scope.clone(),
                ordinal,
            })
            .collect::<Vec<_>>();
        let mut contexts = Contexts(Vec::new());
        while let Some(job) = jobs.pop() {
            if let Err(error) = self.execute_job(job, &mut jobs, &mut contexts, &mut ordinals) {
                while let Some(context) = contexts.0.pop() {
                    self.leave(context);
                }
                return Err(error);
            }
        }
        // A reference may precede the declaration it names. Publish the
        // selected blocks only once all generate constructs have run.
        if !self.nested_blocks.is_empty() {
            let blocks = Arc::new(std::mem::take(&mut self.nested_blocks));
            for item in &mut self.items {
                if !item.scope.is_empty() {
                    item.nested_blocks = Some(blocks.clone());
                }
            }
        }
        if !contexts.0.is_empty() {
            return Err(mismatch());
        }
        Ok(())
    }
    fn execute_job(
        &mut self,
        job: Job,
        jobs: &mut Vec<Job>,
        contexts: &mut Contexts<'b>,
        ordinals: &mut Vec<ScopeCounter>,
    ) -> Result<(), AnalyzerError> {
        match job {
            Job::ExitScope => {
                let context = contexts.0.pop().ok_or_else(mismatch)?;
                self.leave(context);
                Ok(())
            }
            Job::Item { id, scope, ordinal } => self.item_job(id, scope, ordinal, jobs, ordinals),
            Job::Block {
                id,
                parent,
                ordinal,
                index,
            } => self.block_job(id, parent, ordinal, index, jobs, contexts, ordinals),
            Job::Loop {
                id,
                parent,
                ordinal,
                value,
                control,
            } => self.loop_job(id, parent, ordinal, value, control, jobs),
            Job::Update {
                id,
                iteration,
                ordinal,
                value,
                mut control,
            } => {
                let next = match control
                    .delta
                    .and_then(|delta| (value as i32).checked_add(delta))
                {
                    Some(result) => i128::from(result),
                    None => self.next_value(id, value, &iteration, &mut control)?,
                };
                jobs.push(Job::Loop {
                    id,
                    parent: iteration,
                    ordinal,
                    value: next,
                    control,
                });
                Ok(())
            }
        }
    }
    fn item_job(
        &mut self,
        id: BodyItemId,
        scope: Arc<Scope>,
        ordinal: Ordinal,
        jobs: &mut Vec<Job>,
        ordinals: &mut [ScopeCounter],
    ) -> Result<(), AnalyzerError> {
        let kind = &self.tree.syntax_tree.declarations().body_item(id).kind;
        if let BodyItemKind::Region(items) = kind {
            for id in items.iter().rev() {
                jobs.push(Job::Item {
                    id: *id,
                    scope: scope.clone(),
                    ordinal,
                });
            }
            return Ok(());
        }
        if matches!(kind, BodyItemKind::Unit(_)) {
            return Ok(());
        }
        if matches!(
            kind,
            BodyItemKind::Conditional { .. }
                | BodyItemKind::Case { .. }
                | BodyItemKind::Loop { .. }
        ) {
            ordinals[ordinal].ordinal += 1;
            let gen_ordinal = GenerateOrdinal {
                number: ordinals[ordinal].ordinal,
                explicit_names: ordinals[ordinal].explicit_names.clone(),
            };
            match kind {
                BodyItemKind::Conditional {
                    condition,
                    then_body,
                    otherwise,
                } => {
                    let selected = if self.condition(
                        *condition,
                        &scope,
                        "unknown conditional-generate condition",
                    )? {
                        Some(*then_body)
                    } else {
                        *otherwise
                    };
                    if let Some(id) = selected {
                        jobs.push(Job::Block {
                            id,
                            parent: scope,
                            ordinal: gen_ordinal,
                            index: None,
                        });
                    }
                }
                BodyItemKind::Case { selector, arms } => {
                    if let Some(id) = self.case_block(*selector, arms, &scope)? {
                        jobs.push(Job::Block {
                            id,
                            parent: scope,
                            ordinal: gen_ordinal,
                            index: None,
                        });
                    }
                }
                BodyItemKind::Loop {
                    variable,
                    initial,
                    step,
                    body,
                    ..
                } => {
                    // Even a loop with no iterations declares its block array (27.4).
                    if !scope.path.is_empty()
                        && let BodyItemKind::Block {
                            label,
                            leading_label,
                            ..
                        } = &self.tree.declarations().body_item(*body).kind
                        && let Some(label) = label.as_ref().or(leading_label.as_ref())
                    {
                        self.nested_blocks
                            .entry(scope.blocks.clone())
                            .or_default()
                            .insert(instances::normalize_identifier(&label.spelling));
                    }
                    let name = instances::normalize_identifier(&variable.spelling);
                    if step_name(step, self.tree.declarations()).as_deref() != Some(name.as_str()) {
                        return Err(unsupported("genvar update targets a different variable"));
                    }
                    let value = self.value(*initial, &scope, "loop-generate initializer")?;
                    jobs.push(Job::Loop {
                        id,
                        parent: Self::loop_scope(scope, name),
                        ordinal: gen_ordinal,
                        value,
                        control: LoopControl::default(),
                    });
                }
                _ => unreachable!(),
            }
            return Ok(());
        }
        if matches!(kind, BodyItemKind::CheckerInstance { .. }) {
            jobs.push(Job::Block {
                id,
                parent: scope,
                ordinal: GenerateOrdinal {
                    number: 0,
                    explicit_names: ordinals[ordinal].explicit_names.clone(),
                },
                index: None,
            });
            return Ok(());
        }
        if matches!(kind, BodyItemKind::Block { .. }) {
            // The standalone block has the scope and ordinal of `if (1)`.
            ordinals[ordinal].ordinal += 1;
            jobs.push(Job::Block {
                id,
                parent: scope,
                ordinal: GenerateOrdinal {
                    number: ordinals[ordinal].ordinal,
                    explicit_names: ordinals[ordinal].explicit_names.clone(),
                },
                index: None,
            });
            return Ok(());
        }
        self.push(id, &scope);
        Ok(())
    }
    fn block_job(
        &mut self,
        id: BodyItemId,
        parent: Arc<Scope>,
        ordinal: GenerateOrdinal,
        index: Option<(String, i128)>,
        jobs: &mut Vec<Job>,
        contexts: &mut Contexts<'b>,
        ordinals: &mut Vec<ScopeCounter>,
    ) -> Result<(), AnalyzerError> {
        let kind = &self.tree.syntax_tree.declarations().body_item(id).kind;
        if index.is_none()
            && matches!(
                kind,
                BodyItemKind::Conditional { .. } | BodyItemKind::Case { .. }
            )
        {
            ordinals.push(ScopeCounter {
                ordinal: ordinal.number - 1,
                explicit_names: ordinal.explicit_names,
            });
            jobs.push(Job::Item {
                id,
                scope: parent,
                ordinal: ordinals.len() - 1,
            });
            return Ok(());
        }
        let (name, children) = match kind {
            BodyItemKind::CheckerInstance { name, items, .. } => (
                Some(instances::normalize_identifier(&name.spelling)),
                items.clone(),
            ),
            BodyItemKind::Block {
                leading_label,
                label,
                items,
                ..
            } => (
                label
                    .as_ref()
                    .or(leading_label.as_ref())
                    .map(|name| instances::normalize_identifier(&name.spelling)),
                items.clone(),
            ),
            _ => (None, vec![id]),
        };
        if index.is_none()
            && !parent.path.is_empty()
            && let Some(label) = &name
        {
            self.nested_blocks
                .entry(parent.blocks.clone())
                .or_default()
                .insert(label.clone());
        }
        let unnamed = name.is_none();
        let name =
            name.unwrap_or_else(|| unnamed_block_name(ordinal.number, &ordinal.explicit_names));
        if self.keep_parameters && parent.path.is_empty() {
            self.scopes.roots.insert(name.clone());
        }
        let mut name = scope_component(&name);
        if let Some((_, index)) = &index {
            name.push_str(&format!("[{index}]"));
        }
        let mut scope = (*parent).clone();
        scope.indices_only = index.is_some()
            && (parent.path.is_empty() || parent.indices_only)
            && children.iter().all(|&child| {
                matches!(
                    self.tree.declarations().body_item(child).kind,
                    BodyItemKind::Assign(_) | BodyItemKind::Loop { .. }
                )
            });
        scope.blocks.push(name.clone());
        scope.path = if parent.path.is_empty() {
            name
        } else {
            format!("{}.{name}", parent.path)
        };
        if unnamed {
            scope.unnamed_scope_len = scope.path.len();
        }
        let imported = scope::imported(&self.tree);
        if let Some(bindings) = imported.generate_imports.get(&id) {
            scope.indices_only = false;
            for (name, target) in bindings {
                bind_import(&mut scope, name, target, self.session);
            }
        }
        let index_ref = index.as_ref().map(|(name, value)| (name.as_str(), *value));
        // Continuous assignments declare no local types or functions
        // and require no child job or block ordinal of their own.
        if scope.indices_only
            && children.iter().all(|&id| {
                matches!(
                    self.tree.declarations().body_item(id).kind,
                    BodyItemKind::Assign(_)
                )
            })
        {
            let scope = self.prepare_block_contents(&children, scope, index_ref)?;
            for id in children {
                self.push(id, &scope);
            }
            return Ok(());
        }
        let outer_functions = scope
            .block_imports()
            .visible_constant_functions(&self.tree.functions)
            .map(|functions| std::mem::replace(&mut self.tree.functions, functions));
        let aliases = scope.type_aliases(self.module_aliases);
        let outer = std::mem::replace(&mut self.aliases, aliases);
        contexts.0.push(Context {
            outer,
            outer_functions,
        });
        // The block's typedefs, constants and the types of its declarations
        // are bound as those of this instance (IEEE 1800-2023 27.4).
        let tokens = self.tree.declarations().body_item(id).tokens;
        let generate = types::GenerateScope::new(&scope.path, self.tree.declarations(), tokens);
        let outer = self.tree.generate_scope.replace(Arc::new(generate));
        let prepared = self.prepare_block_contents(&children, scope, index_ref);
        self.tree.generate_scope = outer;
        let scope = Arc::new(prepared?);
        jobs.push(Job::ExitScope);
        let mut child_names = collect_scope_names(self.tree.declarations(), None, &children);
        if let Some((var, _)) = &index {
            child_names.insert(var.clone());
        }
        ordinals.push(ScopeCounter {
            ordinal: 0,
            explicit_names: Arc::new(child_names),
        });
        let counter = ordinals.len() - 1;
        for id in children.into_iter().rev() {
            jobs.push(Job::Item {
                id,
                scope: scope.clone(),
                ordinal: counter,
            });
        }
        Ok(())
    }
    // The initializer sees the surrounding binding. From the condition
    // through the update, each iteration sees the same signed 32-bit
    // genvar, with only its value changing (IEEE 1800-2023 27.4).
    fn loop_scope(parent: Arc<Scope>, name: String) -> Arc<Scope> {
        let mut iteration = Arc::unwrap_or_clone(parent);
        for marker in parameters::binding_keys(&name, &iteration.env, 0) {
            iteration.env.remove(&marker);
        }
        insert_parameter_type_markers(
            &mut iteration.env,
            &name,
            ExprType {
                width: 32,
                signed: true,
            },
        );
        iteration.env.insert(parameter_rank_marker(&name), 1);
        iteration.names.remove(&name);
        Arc::make_mut(&mut iteration.shadowed).insert(name.clone());
        iteration.hide_parameter(&name);
        iteration.refresh_parameter_dimensions();
        iteration.literals.remove(&name);
        Arc::new(iteration)
    }
    fn loop_job(
        &mut self,
        id: BodyItemId,
        parent: Arc<Scope>,
        ordinal: GenerateOrdinal,
        value: i128,
        mut control: LoopControl,
        jobs: &mut Vec<Job>,
    ) -> Result<(), AnalyzerError> {
        let BodyItemKind::Loop {
            variable,
            condition,
            body,
            ..
        } = &self.tree.syntax_tree.declarations().body_item(id).kind
        else {
            return Err(mismatch());
        };
        let name = instances::normalize_identifier(&variable.spelling);
        let value = i128::from(value as i32);
        // The loop owns this binding again after its block has been
        // visited. Each elaborated item retains its own immutable snapshot.
        let mut iteration = parent;
        Arc::make_mut(&mut iteration)
            .env
            .insert(name.clone(), value);
        if let Some(range) = &control.range {
            if !range.contains(&(value as i32)) {
                return Ok(());
            }
        } else {
            let bound = self.expression(*condition, &iteration)?;
            if !self.condition_value(bound.as_ref(), &iteration, "loop-generate condition")? {
                return Ok(());
            }
            if let Some((operator, n)) = bound.as_ref().and_then(|b| {
                int_operand(self.tree.declarations(), *condition, b, &iteration, &name)
            }) {
                control.range = match operator {
                    BinaryOp::Lt => n.checked_sub(1).map(|last| i32::MIN..=last),
                    BinaryOp::Le => Some(i32::MIN..=n),
                    BinaryOp::Gt => n.checked_add(1).map(|first| first..=i32::MAX),
                    BinaryOp::Ge => Some(n..=i32::MAX),
                    _ => None,
                };
            }
        }
        // A true literal or a bare constant other than the genvar cannot
        // change. Check the syntax before folding: even a type operand
        // of an expression can depend on the current index.
        if control.iterations == 0
            && match &self.tree.declarations().expression(*condition).kind {
                ExprKind::Literal(_) => true,
                ExprKind::Name(id) => instances::normalize_identifier(&id.spelling) != name,
                _ => false,
            }
        {
            return Err(AnalyzerError::Parse(format!(
                "loop-generate condition for `{name}` is always true (IEEE 1800-2023 27.4)"
            )));
        }
        // A repeated index is an error (27.4). The next index depends only
        // on this one, so Brent's cycle detection needs just one checkpoint,
        // even for a long, sparse or nonmonotonic sequence of valid indices.
        if control.iterations != 0 && control.checkpoint == value as i32 {
            return Err(AnalyzerError::Parse(format!(
                "genvar `{name}` repeats value {value} (IEEE 1800-2023 27.4)"
            )));
        }
        control.iterations += 1;
        if control.iterations.is_power_of_two() {
            control.checkpoint = value as i32;
        }
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or_else(|| unsupported("loop-generate unroll limit exceeded"))?;
        jobs.push(Job::Update {
            id,
            iteration: iteration.clone(),
            ordinal: ordinal.clone(),
            value,
            control,
        });
        jobs.push(Job::Block {
            id: *body,
            parent: iteration,
            ordinal,
            index: Some((name, value)),
        });
        Ok(())
    }
    fn next_value(
        &mut self,
        id: BodyItemId,
        value: i128,
        scope: &Scope,
        control: &mut LoopControl,
    ) -> Result<i128, AnalyzerError> {
        let BodyItemKind::Loop { step, variable, .. } =
            &self.tree.syntax_tree.declarations().body_item(id).kind
        else {
            return Err(mismatch());
        };
        let result = match step {
            ForStep::Expression(id) => {
                let ExprKind::Unary { operator, .. } =
                    &self.tree.syntax_tree.declarations().expression(*id).kind
                else {
                    return Err(mismatch());
                };
                match operator.as_str() {
                    "++" => value.checked_add(1),
                    "--" => value.checked_sub(1),
                    _ => None,
                }
            }
            ForStep::Assignment {
                operator, right, ..
            } => {
                let rhs = self.expression(*right, scope)?;
                if operator == "="
                    && let Some((op, n)) = rhs.as_ref().and_then(|r| {
                        int_operand(
                            self.tree.declarations(),
                            *right,
                            r,
                            scope,
                            &variable.spelling,
                        )
                    })
                {
                    control.delta = match op {
                        BinaryOp::Add => Some(n),
                        BinaryOp::Sub => n.checked_neg(),
                        _ => None,
                    }
                }
                rhs.and_then(|rhs| {
                    next_assignment(&self.tree.functions, value, operator, rhs, &scope.env)
                })
            }
        };
        result.ok_or_else(|| unsupported("genvar update operator"))
    }
    fn case_block(
        &mut self,
        selector: ExprId,
        arms: &[celox_sv_syntax::GenerateCaseArm],
        scope: &Scope,
    ) -> Result<Option<BodyItemId>, AnalyzerError> {
        // A case on a type reference selects the first arm whose type
        // matches, else the default one (IEEE 1800-2023 6.23).
        let native = self.tree.declarations();
        if expression_binding::type_references::reference(selector, native).is_some() {
            let context = PackedDimensions::new(HashMap::default(), &scope.env, &*self.aliases);
            for arm in arms {
                for label in &arm.labels {
                    if expression_binding::type_references::matching(
                        &self.tree,
                        self.session,
                        selector,
                        *label,
                        native,
                        &context,
                    )? {
                        return Ok(Some(arm.body));
                    }
                }
            }
            return Ok(arms
                .iter()
                .find(|arm| arm.labels.is_empty())
                .map(|arm| arm.body));
        }
        let selector = self
            .expression(selector, scope)?
            .ok_or_else(|| unsupported("unknown case-generate selector"))?;
        let types = parameter_types_from_const_env(&scope.env)
            .into_iter()
            .map(|(name, ty)| (name, (ty.width, ty.signed)))
            .collect::<HashMap<_, _>>();
        let integral = |expr: &ConstExpr| {
            typecheck::eval_const_integral_literal_with_types(expr, &*scope.env, &types)
                .ok_or_else(|| unsupported("nonconstant case-generate expression"))
        };
        let selector_value =
            integral(&selector).map_err(|_| unsupported("unknown case-generate selector"))?;
        let self_width = |expr: &ConstExpr, width| {
            if matches!(expr,ConstExpr::Literal(literal)if resize_unbased_fill_literal_for_cast(literal,1,false).is_some())
            {
                1
            } else {
                width
            }
        };
        let mut width = self_width(&selector, selector_value.width);
        let mut signed = selector_value.signed;
        let mut labels = Vec::new();
        let mut default = None;
        for arm in arms {
            if arm.labels.is_empty() {
                if default.replace(arm.body).is_some() {
                    return Err(unsupported("duplicate case-generate default"));
                }
            } else {
                if !arm.colon {
                    return Err(mismatch());
                }
                for id in &arm.labels {
                    let label = self
                        .expression(*id, scope)?
                        .ok_or_else(|| unsupported("unknown case-generate label"))?;
                    let value = integral(&label)?;
                    width = width.max(self_width(&label, value.width));
                    signed &= value.signed;
                    labels.push((label, arm.body));
                }
            }
        }
        let normalize = |expr: ConstExpr| {
            typecheck::eval_generate_case_operand(&expr, &scope.env, &types, width, signed)
                .ok_or_else(|| unsupported("case-generate comparison"))
        };
        let selector = normalize(selector)?;
        let mut selected = None;
        for (label, id) in labels {
            let label = normalize(label)?;
            if label.value == selector.value && label.mask == selector.mask && selected.is_none() {
                selected = Some(id);
            }
        }
        Ok(selected.or(default))
    }
}
// The control belongs to one invocation of the loop. Nested loops and
// other instances may have different bounds for the very same syntax.
#[derive(Default)]
struct LoopControl {
    iterations: usize,
    checkpoint: i32,
    range: Option<std::ops::RangeInclusive<i32>>,
    delta: Option<i32>,
}

/// External name for an unnamed generate block (IEEE 1800-2023 27.6):
/// `genblk<ordinal>`, inserting leading zeros before `<ordinal>` until the
/// name does not conflict with any explicitly declared identifier in the
/// enclosing scope.
fn unnamed_block_name(ordinal: usize, explicit_names: &HashSet<String>) -> String {
    let mut zeros = 0;
    loop {
        let candidate = format!("genblk{}{ordinal}", "0".repeat(zeros));
        if !explicit_names.contains(&candidate) {
            return candidate;
        }
        zeros += 1;
    }
}

/// Collect explicitly declared identifiers directly in the enclosing scope
/// (module/interface/program or outer generate block), including explicitly
/// named generate blocks, for IEEE 1800-2023 27.6 `genblk` collision checks.
fn collect_scope_names(
    native: &celox_sv_syntax::Declarations,
    unit: Option<&celox_sv_syntax::Unit>,
    items: &[BodyItemId],
) -> HashSet<String> {
    use celox_sv_syntax::{
        ClockingKind, DataDeclaration, ParameterKind, PortKind, StatementKind, TypeAliasTarget,
    };
    let mut names = HashSet::default();
    if let Some(unit) = unit {
        if let Some(parameters) = &unit.parameters {
            for parameter in parameters {
                names.insert(instances::normalize_identifier(&parameter.name.spelling));
                if let ParameterKind::Value { data_type, .. } = &parameter.kind {
                    collect_enum_names(native, *data_type, &mut names);
                }
            }
        }
        for port in &unit.ports {
            match &port.kind {
                PortKind::Named(name) | PortKind::Explicit { name, .. } => {
                    names.insert(instances::normalize_identifier(&name.spelling));
                }
                PortKind::NonAnsi(Some(expr)) => {
                    if let ExprKind::Name(name) = &native.expression(*expr).kind {
                        names.insert(instances::normalize_identifier(&name.spelling));
                    }
                }
                _ => {}
            }
            if let Some(data_type) = port.data_type {
                collect_enum_names(native, data_type, &mut names);
            }
        }
    }
    let mut pending = items.to_vec();
    while let Some(id) = pending.pop() {
        let item = native.body_item(id);
        match &item.kind {
            BodyItemKind::Region(children) => pending.extend(children.iter().copied()),
            BodyItemKind::Data(data) => match native.data_declaration(*data) {
                DataDeclaration::Variables(decl) | DataDeclaration::Constructed(decl) => {
                    collect_enum_names(native, decl.data_type, &mut names);
                    for var in &decl.variables {
                        names.insert(instances::normalize_identifier(&var.name.spelling));
                    }
                }
                DataDeclaration::Unconverted(_) => {}
            },
            BodyItemKind::Net(net) => {
                let net = native.net_declaration(*net);
                collect_enum_names(native, net.data_type, &mut names);
                for var in &net.variables {
                    names.insert(instances::normalize_identifier(&var.name.spelling));
                }
            }
            BodyItemKind::Parameter(param_decl) => {
                for parameter in &native.parameter_declaration(*param_decl).parameters {
                    names.insert(instances::normalize_identifier(&parameter.name.spelling));
                    if let ParameterKind::Value { data_type, .. } = &parameter.kind {
                        collect_enum_names(native, *data_type, &mut names);
                    }
                }
            }
            BodyItemKind::Instance(inst) => {
                for instance in &native.instantiation(*inst).instances {
                    names.insert(instances::normalize_identifier(&instance.name.spelling));
                }
            }
            BodyItemKind::CheckerInstance { name, .. } => {
                names.insert(instances::normalize_identifier(&name.spelling));
            }
            BodyItemKind::LogicGate(gate) => {
                for instance in &gate.instances {
                    if let Some(name) = &instance.name {
                        names.insert(instances::normalize_identifier(&name.spelling));
                    }
                }
            }
            BodyItemKind::Subroutine(sub) => {
                let sub = native.subroutine(*sub);
                if sub.scope.is_empty() {
                    names.insert(instances::normalize_identifier(&sub.name.spelling));
                }
            }
            BodyItemKind::Dpi(dpi) => {
                let dpi = native.dpi_declaration(*dpi);
                if dpi.import {
                    names.insert(instances::normalize_identifier(&dpi.name.spelling));
                }
            }
            BodyItemKind::TypeAlias(alias) => {
                let alias = native.type_alias(*alias);
                names.insert(instances::normalize_identifier(&alias.name.spelling));
                if let TypeAliasTarget::DataType(ty) = &alias.target {
                    collect_enum_names(native, *ty, &mut names);
                }
            }
            BodyItemKind::Modport(modports) => {
                for modport in &native.modport_declaration(*modports).modports {
                    names.insert(instances::normalize_identifier(&modport.name.spelling));
                }
            }
            BodyItemKind::Unit(nested) => {
                names.insert(instances::normalize_identifier(
                    &native.unit(*nested).name.spelling,
                ));
            }
            BodyItemKind::Assertion(assertion) => {
                names.insert(instances::normalize_identifier(
                    &native.assertion_declaration(*assertion).name.spelling,
                ));
            }
            BodyItemKind::Covergroup(covergroup) => {
                names.insert(instances::normalize_identifier(
                    &native.covergroup(*covergroup).name.spelling,
                ));
            }
            BodyItemKind::Clocking(clocking) => {
                let decl = native.clocking(*clocking);
                if decl.kind != ClockingKind::DefaultReference
                    && let Some(name) = &decl.name
                {
                    names.insert(instances::normalize_identifier(&name.spelling));
                }
            }
            BodyItemKind::Procedure(procedure) => {
                let mut stmt = native.statement(native.procedure(*procedure).body);
                while let StatementKind::Timing { body, .. } | StatementKind::Wait { body, .. } =
                    &stmt.kind
                {
                    stmt = native.statement(*body);
                }
                if let Some(label) = stmt.block_name().or(stmt.label.as_ref()) {
                    names.insert(instances::normalize_identifier(&label.spelling));
                }
            }
            BodyItemKind::Block { .. }
            | BodyItemKind::Conditional { .. }
            | BodyItemKind::Case { .. }
            | BodyItemKind::Loop { .. } => {
                collect_generate_block_labels(native, id, &mut names);
            }
            BodyItemKind::Unconverted { category, .. } => {
                let tokens = item.tokens;
                match category.as_str() {
                    "genvar" => {
                        for token in native
                            .token_slice()
                            .range(tokens.range())
                            .filter(|token| token.text != "genvar")
                        {
                            if let Some(ident) = token.identifier() {
                                names.insert(instances::normalize_identifier(ident));
                            }
                        }
                    }
                    "class" => {
                        if let Some(class) = native.classes.iter().find(|c| c.tokens == tokens) {
                            names.insert(instances::normalize_identifier(&class.name.spelling));
                        }
                    }
                    "nettype" => {
                        if let Some(nettype) = native.nettypes.iter().find(|n| n.tokens == tokens) {
                            names.insert(instances::normalize_identifier(&nettype.name.spelling));
                        }
                    }
                    "let" => {
                        if let Some(let_decl) = native.lets.iter().find(|l| l.tokens == tokens) {
                            names.insert(instances::normalize_identifier(&let_decl.name.spelling));
                        }
                    }
                    "checker" => {
                        if let Some(ident) = native
                            .token_slice()
                            .range(tokens.range())
                            .filter(|token| !token.is_trivia())
                            .skip_while(|token| token.text != "checker")
                            .nth(1)
                            .and_then(|token| token.identifier())
                        {
                            names.insert(instances::normalize_identifier(ident));
                        }
                    }
                    _ => {}
                }
            }
            BodyItemKind::Assign(_)
            | BodyItemKind::Defparam(_)
            | BodyItemKind::Specify(_)
            | BodyItemKind::ElaborationTask(_)
            | BodyItemKind::PackageBinding(_)
            | BodyItemKind::Time(_) => {}
        }
    }
    names
}

fn collect_generate_block_labels(
    native: &celox_sv_syntax::Declarations,
    id: BodyItemId,
    names: &mut HashSet<String>,
) {
    match &native.body_item(id).kind {
        BodyItemKind::Block {
            leading_label,
            label,
            ..
        } => {
            if let Some(label) = label.as_ref().or(leading_label.as_ref()) {
                names.insert(instances::normalize_identifier(&label.spelling));
            }
        }
        BodyItemKind::Conditional {
            then_body,
            otherwise,
            ..
        } => {
            collect_generate_block_labels(native, *then_body, names);
            if let Some(otherwise) = otherwise {
                collect_generate_block_labels(native, *otherwise, names);
            }
        }
        BodyItemKind::Case { arms, .. } => {
            for arm in arms {
                collect_generate_block_labels(native, arm.body, names);
            }
        }
        BodyItemKind::Loop { body, .. } => {
            collect_generate_block_labels(native, *body, names);
        }
        BodyItemKind::Region(items) => {
            for &item in items {
                collect_generate_block_labels(native, item, names);
            }
        }
        _ => {}
    }
}

fn collect_enum_names(
    native: &celox_sv_syntax::Declarations,
    id: celox_sv_syntax::TypeId,
    names: &mut HashSet<String>,
) {
    if let celox_sv_syntax::DataTypeKind::Enum { items, .. } = &native.data_type(id).kind {
        for item in items {
            names.insert(instances::normalize_identifier(&item.name.spelling));
        }
    }
}

#[cfg(test)]
thread_local! {
    static REUSE: std::cell::Cell<bool>=const {std::cell::Cell::new(true)};
    static BOUND: std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
}

// Bind and evaluate the first comparison and update in the ordinary
// order. Only reuse operations on the signed 32-bit genvar and a known,
// invariant operand of the same type. Check the syntax as well as the
// bound value: folding a call or a select can hide a use of the genvar.
fn int_operand<'a>(
    native: &celox_sv_syntax::Declarations,
    id: ExprId,
    bound: &'a ConstExpr,
    scope: &Scope,
    genvar: &str,
) -> Option<(&'a BinaryOp, i32)> {
    let ExprKind::Binary { left, right, .. } = &native.expression(id).kind else {
        return None;
    };
    if !matches!(&native.expression(*left).kind,ExprKind::Name(n) if n.spelling==genvar) {
        return None;
    }
    let operand = &native.expression(*right).kind;
    let ConstExpr::Binary { left, op, right } = bound else {
        return None;
    };
    if !matches!(left.as_ref(),ConstExpr::Ident(name) if name==genvar) {
        return None;
    }
    let n = match operand {
        ExprKind::Literal(text) => selects::fixed_int_text(text)?,
        ExprKind::Name(name) if name.spelling != genvar => {
            let name = &name.spelling;
            let value = *scope.env.get(name)?;
            let ty = parameter_type_from_const_env(&scope.env, name)?;
            if scope.env.get(&parameter_marker(name)) != Some(&value)
                || !ty.signed
                || ty.width != 32
            {
                return None;
            }
            i32::try_from(value).ok()?
        }
        _ => return None,
    };
    match right.as_ref() {
        ConstExpr::Literal(text) if selects::fixed_int_text(text)? == n => {}
        ConstExpr::Ident(name) if matches!(operand, ExprKind::Name(raw) if &raw.spelling==name) => {
        }
        _ => return None,
    }
    #[cfg(test)]
    {
        if !REUSE.get() {
            return None;
        }
        BOUND.set(BOUND.get() + 1);
    }
    Some((op, n))
}

fn step_name(step: &ForStep, native: &celox_sv_syntax::Declarations) -> Option<String> {
    let id = match step {
        ForStep::Assignment { left, .. } => *left,
        ForStep::Expression(id) => match native.expression(*id).kind {
            ExprKind::Unary { expression, .. } => expression,
            _ => return None,
        },
    };
    match &native.expression(id).kind {
        ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
        _ => None,
    }
}
fn next_assignment(
    functions: &const_functions::ConstantFunctions,
    value: i128,
    operator: &str,
    rhs: ConstExpr,
    env: &ConstEnv,
) -> Option<i128> {
    if operator == "=" {
        return eval_ast_const_expr(functions, &rhs, env);
    }
    let op = constants::binary_op_from_text(operator.strip_suffix('=')?)?;
    eval_ast_const_expr(
        functions,
        &ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal(format_typed_parameter_literal(
                value, 32, true,
            ))),
            op,
            right: Box::new(rhs),
        },
        env,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nonterminating_generate_loops() {
        for (control, reason) in [
            ("i = -1; i <= 2; i = -1", "repeats value -1"),
            ("i = 0; i >= 0; i = i == 1 ? 0 : i + 1", "repeats value"),
            ("i = 0; i < 8; i = i == 6 ? 3 : i + 1", "repeats value"),
            ("i = 0; 1'b1; i++", "always true"),
            ("i = 0; ENABLE; i++", "always true"),
        ] {
            let text = format!(
                "module Top; localparam bit ENABLE = 1; for (genvar {control}) begin : g end endmodule"
            );
            let error = crate::analyze_source(&text, Path::new("genvar_cycle.sv")).unwrap_err();
            assert!(error.to_string().contains(reason), "{control}: {error}");
        }
        let text = "module Top; for (genvar i=3; i; i--) begin : g end endmodule";
        crate::analyze_source(text, Path::new("count_down.sv")).unwrap();
    }

    #[test]
    fn genvar_controls_agree_with_per_iteration_binding() {
        for (source, cached) in [
            (
                "for (genvar i=-2; i<2; i=i+1) begin : outer
                for(genvar j=4; j>=0; j=j-2) begin : inner
                    wire signed [31:0] v = i*5+j;
                end
              end",
                true,
            ),
            (
                "localparam int N=6; localparam int Step=2;
              for (genvar i=0; i<N; i=i+Step) begin : g
                  wire [3:0] v=i;
              end",
                true,
            ),
            (
                "for (genvar i=2; i>=0; i=i-1) begin : outer
                  localparam int N=i+2;
                  for(genvar j=0; j<N; j++) begin : inner
                      wire [3:0] v=i+j;
                  end
              end",
                true,
            ),
            (
                "for (genvar i=2147483646; i>=2147483646; i=i+1) begin : g
                  wire signed [31:0] v=i;
              end",
                true,
            ),
            (
                "for (genvar i=0; i < (i<3 ? 5 : 0); i=i+(i==1 ? 2 : 1)) begin : g
                  wire [2:0] v=i;
              end",
                false,
            ),
            (
                "for (genvar i=-1; i<32'd2; i++) begin : g
                  wire signed [31:0] v=i;
              end",
                false,
            ),
            (
                "for (genvar i=0; i<32'sbx; i++) begin : g
                  wire [1:0] v=i;
              end",
                false,
            ),
        ] {
            let text = format!("module Top(); {source} endmodule");
            let analyze = || crate::analyze_source(&text, Path::new("genvar_controls.sv"));
            BOUND.set(0);
            let shared = analyze();
            assert_eq!(BOUND.get() > 0, cached, "{source}");
            REUSE.set(false);
            let ordinary = analyze();
            REUSE.set(true);
            assert_eq!(shared.unwrap(), ordinary.unwrap(), "{source}");
        }
    }
    #[test]
    fn root_function_seeding_defers_explicit_region_declarations() {
        let session = &mut Session::default();
        let tree=crate::source_tree::parse_scope_fixture("module M;function automatic int rootf();return 1;endfunction generate function automatic int regionf();return 2;endfunction endgenerate endmodule",Path::new("native-root-seeding.sv")).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let env = ConstEnv::default();
        let aliases = TypeAliases::default();
        let seeded = items_with_literal_use(
            &tree,
            session,
            &env,
            &aliases,
            LiteralUse::RootSubroutines,
            None,
        )
        .unwrap();
        let all = items_with_literal_use(
            &tree,
            session,
            &env,
            &aliases,
            LiteralUse::Subroutines,
            None,
        )
        .unwrap();
        assert_eq!(seeded.items.len(), 1);
        assert_eq!(all.items.len(), 2);
        assert!(
            matches!(tree.declarations().body_item(seeded.items[0].id).kind, BodyItemKind::Subroutine(id) if tree.declarations().subroutine(id).name.spelling == "rootf")
        );
    }
}
