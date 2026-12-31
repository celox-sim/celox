//! The subroutines of a class: dispatchers, constructors, methods and `$cast` helpers.
use super::*;

/// The body of a dispatcher `dispatcher` of a virtual method, lowered in
/// scope `tree`: a call of the override in `targets` for the class of
/// `this`, the first of `params`, passing the formals on (IEEE 1800-2023
/// 8.20). `targets` holds the classes the scope sees: `null` dereferenced
/// is an error (8.4), and so is an object of another class, which the
/// dispatcher has no override for, rather than a call of none.
pub(super) fn dispatch_body(
    tree: &AnalysisContext<'_>,
    dispatcher: &str,
    targets: &[(String, Vec<u32>)],
    params: &[SubroutineParam],
    result: Option<&str>,
) -> Stmt {
    let this = Expr::Ident(params[0].name.clone());
    let items = dispatch_items(targets, params, result);
    let null_dereference = classes::object_call(
        system_functions::ObjectOp::Load(system_functions::ObjectField {
            offset: 0,
            width: 8,
            signed: false,
            handle: None,
            four_state: false,
            nullable: false,
            real: false,
            key: crate::system_functions::ChangeKey::None,
        }),
        vec![this.clone()],
    );
    let class_of = classes::object_call(system_functions::ObjectOp::ClassOf, vec![this]);
    let unknown_class = Stmt::SystemTask {
        task: system_functions::SystemTask::Fatal,
        args: vec![
            SystemTaskArg::Expr(Expr::Literal("1".into())),
            SystemTaskArg::Str(unknown_class_message(tree, dispatcher)),
            SystemTaskArg::Expr(class_of.clone()),
        ],
        site: None,
        assertion: None,
        home: None,
    };
    Stmt::Case {
        kind: CaseKind::Exact,
        selector: class_of.clone(),
        items,
        // The class of `null` is 0 (see `ObjectOp::ClassOf`).
        default: Some(vec![Stmt::If {
            condition: Expr::Binary {
                left: Box::new(class_of),
                op: BinaryOp::Eq,
                right: Box::new(Expr::Literal("32'd0".into())),
            },
            then_body: vec![Stmt::Eval(null_dereference)],
            else_body: vec![unknown_class],
        }]),
    }
}

/// The message of the error of dispatcher `dispatcher`, lowered in scope
/// `tree`, for an object of a class it has no override for.
fn unknown_class_message(tree: &AnalysisContext<'_>, dispatcher: &str) -> String {
    let method = dispatcher.strip_suffix("$virtual").unwrap_or(dispatcher);
    let scope = tree
        .root_unit()
        .map_or_else(|_| "$unit".to_owned(), |unit| unit.name.spelling.clone());
    format!(
        "virtual method `{method}`, as `{scope}` dispatches it, has no override \
         for an object of class %0d"
    )
}

/// `dispatcher`, which [`dispatch_body`] lowered in another scope, as scope
/// `tree` dispatches: the error for an object of a class it has no
/// override for names `tree`.
pub(in crate::ast) fn dispatch_in(tree: &AnalysisContext<'_>, dispatcher: &mut Subroutine) {
    let message = unknown_class_message(tree, &dispatcher.name);
    if let Some(Stmt::Case {
        default: Some(default),
        ..
    }) = dispatcher.body.first_mut()
        && let [Stmt::If { else_body, .. }] = default.as_mut_slice()
        && let [Stmt::SystemTask { args, .. }] = else_body.as_mut_slice()
        && let Some(SystemTaskArg::Str(text)) = args.get_mut(1)
    {
        *text = message;
    }
}

/// The arms of a dispatcher with formals `params` and result `result`: each
/// calls one of `targets` for the objects of its classes.
fn dispatch_items(
    targets: &[(String, Vec<u32>)],
    params: &[SubroutineParam],
    result: Option<&str>,
) -> Vec<CaseItemBase<Expr, LValue>> {
    let args = params
        .iter()
        .map(|param| {
            Some(
                if param.direction.is_reference() && !param.leaves.is_empty() {
                    Expr::Concat(param.leaves.iter().cloned().map(Expr::Ident).collect())
                } else {
                    Expr::Ident(param.name.clone())
                },
            )
        })
        .collect::<Vec<_>>();
    targets
        .iter()
        .map(|(target, classes)| {
            let call = match result {
                Some(result) => Stmt::Assign {
                    lhs: LValue::Ident(result.to_owned()),
                    rhs: Expr::Call {
                        callee: Callee::Subroutine(target.clone()),
                        args: args.clone(),
                        arg_order: Vec::new(),
                    },
                    nonblocking: false,
                },
                None => Stmt::Call {
                    name: target.clone(),
                    args: args.clone(),
                    arg_order: Vec::new(),
                },
            };
            CaseItemBase {
                labels: class_labels(classes),
                body: vec![call],
            }
        })
        .collect()
}

fn class_labels(classes: &[u32]) -> Vec<CaseLabel<Expr>> {
    classes
        .iter()
        .map(|id| CaseLabel::Value(Expr::Literal(format!("32'd{id}"))))
        .collect()
}

/// Add to `dispatcher`, a dispatcher [`dispatch_body`] lowered, the arms
/// calling each of `targets` for the objects of its classes.
pub(in crate::ast) fn extend_dispatch(dispatcher: &mut Subroutine, targets: &[(String, Vec<u32>)]) {
    let items = dispatch_items(
        targets,
        &dispatcher.params,
        dispatcher.return_var.as_deref(),
    );
    if let Some(Stmt::Case { items: known, .. }) = dispatcher.body.first_mut() {
        known.extend(items);
    }
}

/// Add to `cast`, the `$cast` helper of a class, the classes `ids` whose
/// objects it assigns (IEEE 1800-2023 8.16).
pub(in crate::ast) fn extend_cast(cast: &mut Subroutine, ids: &[u32]) {
    if let Some(Stmt::Case { items, .. }) = cast.body.first_mut()
        && let Some(item) = items.first_mut()
    {
        item.labels.extend(class_labels(ids));
    }
}

/// The `super.new(args)` call that starts constructor body `items`, as its
/// index in `items` and its arguments (IEEE 1800-2023 8.15, 8.17).
pub(super) fn super_new<'a>(
    native: &'a celox_sv_syntax::Declarations,
    items: &[celox_sv_syntax::StatementId],
) -> Option<(usize, &'a [celox_sv_syntax::Argument])> {
    use celox_sv_syntax::{ExprKind, StatementKind};
    let (index, statement) = items.iter().enumerate().find(|(_, id)| {
        !matches!(
            native.statement(**id).kind,
            StatementKind::Declaration(_) | StatementKind::Empty
        )
    })?;
    let StatementKind::Expression(root) = native.statement(*statement).kind else {
        return None;
    };
    let root = expression_binding::ungroup(root, native);
    let (callee, arguments) = match &native.expression(root).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (root, &[][..]),
    };
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(callee).kind
    else {
        return None;
    };
    (separator == "."
        && name.spelling == "new"
        && matches!(&native.expression(*expression).kind,
            ExprKind::Name(name) if name.spelling == "super"))
    .then_some((index, arguments))
}

impl BodyBuilder<'_, '_, '_> {
    /// The statements a constructor of `class` runs before its body, on the
    /// object `this` its caller allocated: return `this` as `result`, call
    /// the constructor of the base with `arguments`, and initialize the
    /// properties the class declares (IEEE 1800-2023 8.7, 8.8, 8.17).
    pub(super) fn constructor_prologue(
        &mut self,
        class: &classes::Class,
        this: &str,
        result: &str,
        arguments: &[celox_sv_syntax::Argument],
    ) -> Converted<Vec<Stmt>> {
        let mut body = self.constructor_setup(class, this, result);
        body.extend(self.constructor_super_new(class, this, arguments)?);
        body.extend(self.constructor_property_initializers(class, this)?);
        Ok(body)
    }

    /// Initial constructor bookkeeping before any base call or formal unpacking:
    /// return `this` as `result`, register constraint programs, and record the
    /// enclosing module instance before a base constructor may call an override.
    pub(super) fn constructor_setup(
        &mut self,
        class: &classes::Class,
        this: &str,
        result: &str,
    ) -> Vec<Stmt> {
        let mut body = vec![Stmt::Assign {
            lhs: LValue::Ident(result.to_owned()),
            rhs: Expr::Ident(this.to_owned()),
            nonblocking: false,
        }];
        body.extend(class.program_registration(&self.session.types));
        // An object of a class of a module records the module instance it
        // is created in, before a base constructor may call an override.
        if let Some(property) = class
            .properties
            .iter()
            .find(|property| property.hidden && property.owner == class.name)
        {
            body.push(Stmt::Eval(classes::object_call(
                system_functions::ObjectOp::Store(property.field),
                vec![
                    Expr::Ident(this.to_owned()),
                    Expr::Ident(
                        virtual_interfaces::VirtualInterfaceSignal::Identity {
                            handle: module_overrides::MODULE_HANDLE.to_owned(),
                        }
                        .name(),
                    ),
                ],
            )));
        }
        body
    }

    /// Call the base class constructor with `arguments`, evaluated in the
    /// constructor's current scope (IEEE 1800-2023 8.15, 8.17).
    pub(super) fn constructor_super_new(
        &mut self,
        class: &classes::Class,
        this: &str,
        arguments: &[celox_sv_syntax::Argument],
    ) -> Converted<Vec<Stmt>> {
        let native = self.syntax().declarations();
        let Some(base) = &class.base else {
            return Ok(Vec::new());
        };
        let base = classes::class(
            &self.tree,
            self.session,
            base,
            &self.dims.const_env,
            &self.dims.type_aliases,
        )?;
        if let Some(method) = base.method("new") {
            expression_binding::check_member_access(
                &self.tree,
                self.session,
                &self.dims,
                &method.owner,
                &method.name,
                method.qualifiers.local,
                method.qualifiers.protected,
            )?;
        }
        let mut args = vec![Some(Expr::Ident(this.to_owned()))];
        let (actuals, order) = base.constructor_arguments(arguments)?;
        let name = classes::Class::subroutine_name(&base.name, "new");
        for (index, actual) in actuals.into_iter().enumerate() {
            args.push(
                actual
                    .map(|value| {
                        // The formals start with the object's handle.
                        let mut value = expression_binding::bind_argument(
                            &name,
                            index + 1,
                            value,
                            native,
                            &self.tree,
                            &self.dims,
                            self.session,
                        )?;
                        self.rename_expr(&mut value);
                        Ok::<_, AnalyzerError>(value)
                    })
                    .transpose()?,
            );
        }
        Ok(vec![Stmt::Call {
            name,
            args,
            arg_order: std::iter::once(0)
                .chain(order.into_iter().map(|index| index + 1))
                .collect(),
        }])
    }

    /// Initialize `class`'s own properties in class scope + `this`, temporarily
    /// popping the constructor's formal/local scope so `new()`'s formal
    /// parameters and leading declarations do not shadow class or enclosing
    /// scope names (IEEE 1800-2023 8.7, 8.17, 23.9).
    pub(super) fn constructor_property_initializers_in_class_scope(
        &mut self,
        class: &classes::Class,
        this: &str,
    ) -> Converted<Vec<Stmt>> {
        let dims = self.dims.clone();
        let type_aliases = self.type_aliases.clone();
        let names = self.names.clone();
        let tree = self.tree.clone();
        let outer_contexts = self.outer_contexts.clone();
        self.pop_scope();
        let result = self.constructor_property_initializers(class, this);
        self.dims = dims;
        self.type_aliases = type_aliases;
        self.names = names;
        self.tree = tree;
        self.outer_contexts = outer_contexts;
        result
    }

    /// Initialize the properties declared by `class` itself (IEEE 1800-2023
    /// 8.7, 8.17).
    pub(super) fn constructor_property_initializers(
        &mut self,
        class: &classes::Class,
        this: &str,
    ) -> Converted<Vec<Stmt>> {
        let native = self.syntax().declarations();
        let mut body = Vec::new();
        let own = class.base_properties..class.properties.len();
        for (index, property) in own.clone().zip(class.own_properties()) {
            body.extend(self.aggregate_initializers(class, this, index)?);
            // A fixed-size array property holds its elements in a container
            // of its own (see `classes::Property::storage`).
            if let Some(storage) = property.storage.as_deref() {
                // A structure initializer already stored the array with
                // its other members, even if this is a later leaf.
                if class.aggregates.iter().any(|aggregate| {
                    aggregate.owner == property.owner
                        && aggregate.initializer.is_some()
                        && property.name.starts_with(&format!("{}.", aggregate.name))
                }) {
                    continue;
                }
                let mut value = match property.initializer {
                    Some(initializer) => containers::fixed_assignment(
                        initializer,
                        &self.tree,
                        self.session,
                        &self.dims,
                        storage,
                    )?,
                    None => containers::fixed_default(storage),
                };
                self.rename_expr(&mut value);
                body.push(Stmt::Eval(classes::object_call(
                    system_functions::ObjectOp::Store(property.field),
                    vec![Expr::Ident(this.to_owned()), value],
                )));
                continue;
            }
            let Some(initializer) = property.initializer else {
                // Each object has its own synchronization object for each
                // event property (IEEE 1800-2023 15.5).
                if let Some(initial) = property
                    .r#type
                    .union_initial_value(property.field.width as usize)
                {
                    body.push(Stmt::Eval(classes::object_call(
                        system_functions::ObjectOp::Store(property.field),
                        vec![
                            Expr::Ident(this.to_owned()),
                            Expr::Literal(typecheck::format_integral_literal_binary(&initial)),
                        ],
                    )));
                } else if events::is_event(&property.r#type) {
                    body.push(Stmt::Eval(classes::object_call(
                        system_functions::ObjectOp::Store(property.field),
                        vec![Expr::Ident(this.to_owned()), events::new_event()],
                    )));
                }
                continue;
            };
            if let Some(container) = property.r#type.container().map(|c| &**c) {
                let mut value = containers::assignment(
                    initializer,
                    &self.tree,
                    self.session,
                    &self.dims,
                    container,
                )?;
                self.rename_expr(&mut value);
                body.push(Stmt::Eval(classes::object_call(
                    system_functions::ObjectOp::Store(property.field),
                    vec![Expr::Ident(this.to_owned()), value],
                )));
                continue;
            }
            let mut value = match property.r#type.class_in(&self.session.types) {
                Some(class) => expression_binding::object_constructor(
                    &self.tree,
                    self.session,
                    initializer,
                    native,
                    &self.dims,
                    &class,
                )?,
                None => None,
            };
            expression_binding::check_chandle_assignment(
                property.r#type.is_chandle() && property.r#type.unpacked_ranges.is_empty(),
                initializer,
                &self.tree,
                native,
                &self.dims,
                self.session,
            )?;
            let mut value = match value.take() {
                Some(value) => value,
                None => expression_binding::bind_value(
                    initializer,
                    native,
                    &self.tree,
                    self.session,
                    &self.dims,
                    Some(&dimensions_from_type(&property.r#type)),
                )?,
            };
            if property.field.handle == Some(system_functions::HandleProperty::String)
                && !property.string_array_field()
            {
                value = expression_binding::string_operand(value, &self.dims);
            }
            self.rename_expr(&mut value);
            body.push(Stmt::Eval(classes::object_call(
                system_functions::ObjectOp::Store(property.field),
                vec![Expr::Ident(this.to_owned()), value],
            )));
        }
        body.extend(self.aggregate_initializers(class, this, own.end)?);
        Ok(body)
    }
}

/// Enforce IEEE 1800-2023 8.19 for uninitialized instance `const` properties
/// inside `class`'s constructor: each such property may be assigned only on
/// `this` (never on another object handle) and at most once on any execution
/// path.
pub(super) fn check_constructor_const_assignments(
    class: &classes::Class,
    this: &str,
    sections: &[&[Stmt]],
) -> Converted<()> {
    let const_fields: HashMap<system_functions::ObjectField, (&classes::Property, usize)> = class
        .own_properties()
        .iter()
        .filter(|property| property.constant && property.initializer.is_none())
        .enumerate()
        .map(|(index, property)| (property.field, (property, index)))
        .collect();
    if const_fields.is_empty() {
        return Ok(());
    }
    let checker = ConstChecker { this, const_fields };
    let mut state = ConstFlowState::empty();
    let mut exits = ConstExits::default();
    for section in sections {
        checker.check_stmts(section, &mut state, &mut exits)?;
    }
    Ok(())
}

#[derive(Clone)]
struct ConstFlowState {
    /// Indices of own uninitialized `const` properties that may already have
    /// been assigned along some control-flow path reaching this point.
    assigned: HashSet<usize>,
    /// Synthetic saved-operand temporaries (`update%...`) known to hold `this`.
    this_temps: HashSet<String>,
    reachable: bool,
}

impl ConstFlowState {
    fn empty() -> Self {
        Self {
            assigned: HashSet::default(),
            this_temps: HashSet::default(),
            reachable: true,
        }
    }

    fn unreachable() -> Self {
        Self {
            assigned: HashSet::default(),
            this_temps: HashSet::default(),
            reachable: false,
        }
    }

    fn merge_from(&mut self, other: &Self) {
        if !other.reachable {
            return;
        }
        if !self.reachable {
            *self = other.clone();
            return;
        }
        self.assigned.extend(other.assigned.iter().copied());
        self.this_temps
            .retain(|name| other.this_temps.contains(name));
    }
}

#[derive(Default)]
struct ConstExits {
    breaks: Vec<HashSet<usize>>,
    continues: Vec<HashSet<usize>>,
    disables: HashMap<u64, Vec<HashSet<usize>>>,
}

struct ConstChecker<'a> {
    this: &'a str,
    const_fields: HashMap<system_functions::ObjectField, (&'a classes::Property, usize)>,
}

impl ConstChecker<'_> {
    fn is_this(&self, receiver: Option<&Expr>, state: &ConstFlowState) -> bool {
        matches!(
            receiver,
            Some(Expr::Ident(name)) if name == self.this || state.this_temps.contains(name)
        )
    }

    fn record_write(
        &self,
        field: &system_functions::ObjectField,
        receiver: Option<&Expr>,
        state: &mut ConstFlowState,
    ) -> Converted<()> {
        if let Some(&(property, index)) = self.const_fields.get(field)
            && (!self.is_this(receiver, state) || !state.assigned.insert(index))
        {
            return Err(AnalyzerError::ConstPropertyAssignment {
                owner: property.owner.clone(),
                name: property.name.clone(),
            });
        }
        Ok(())
    }

    fn check_stmts(
        &self,
        stmts: &[Stmt],
        state: &mut ConstFlowState,
        exits: &mut ConstExits,
    ) -> Converted<()> {
        let mut dead: Option<(ConstFlowState, ConstExits)> = None;
        for stmt in stmts {
            if !state.reachable {
                let (dead_state, dead_exits) =
                    dead.get_or_insert_with(|| (ConstFlowState::empty(), ConstExits::default()));
                self.check_stmt(stmt, dead_state, dead_exits)?;
                continue;
            }
            self.check_stmt(stmt, state, exits)?;
        }
        Ok(())
    }

    fn check_loop_iteration(
        &self,
        kind: &LoopKind<Expr>,
        condition: Option<&Expr>,
        step: &[Stmt],
        body: &[Stmt],
        start: &ConstFlowState,
        exits: &mut ConstExits,
    ) -> Converted<ConstFlowState> {
        let mut iter = start.clone();
        if !matches!(kind, LoopKind::DoWhile)
            && let Some(cond) = condition
        {
            self.check_expr(cond, &mut iter)?;
        }
        self.check_stmts(body, &mut iter, exits)?;
        for continued in std::mem::take(&mut exits.continues) {
            iter.merge_from(&ConstFlowState {
                assigned: continued,
                this_temps: HashSet::default(),
                reachable: true,
            });
        }
        if iter.reachable {
            self.check_stmts(step, &mut iter, exits)?;
            if matches!(kind, LoopKind::DoWhile)
                && let Some(cond) = condition
            {
                self.check_expr(cond, &mut iter)?;
            }
        }
        Ok(iter)
    }

    fn check_stmt(
        &self,
        stmt: &Stmt,
        state: &mut ConstFlowState,
        exits: &mut ConstExits,
    ) -> Converted<()> {
        match stmt {
            Stmt::Assign { lhs, rhs, .. } => {
                self.check_expr(rhs, state)?;
                if let LValue::Ident(name) = lhs {
                    if name.starts_with("update%")
                        && matches!(
                            rhs,
                            Expr::Ident(src) if src == self.this || state.this_temps.contains(src)
                        )
                    {
                        state.this_temps.insert(name.clone());
                    } else {
                        state.this_temps.remove(name);
                    }
                } else {
                    state.this_temps.remove(lhs.name());
                }
            }
            Stmt::AssignConcat { parts, rhs, .. } => {
                self.check_expr(rhs, state)?;
                for part in parts {
                    state.this_temps.remove(part.name());
                }
            }
            Stmt::ProceduralAssign { lhs, rhs }
            | Stmt::Force { lhs, rhs, .. }
            | Stmt::ForceStore { lhs, rhs } => {
                self.check_expr(rhs, state)?;
                state.this_temps.remove(lhs.name());
            }
            Stmt::Deassign { lhs } | Stmt::Release { lhs, .. } => {
                state.this_temps.remove(lhs.name());
            }
            Stmt::Local { name, init } => {
                if let Some(expr) = init {
                    self.check_expr(expr, state)?;
                }
                state.this_temps.remove(name);
            }
            Stmt::Eval(expr) => self.check_expr(expr, state)?,
            Stmt::Call {
                args, arg_order, ..
            } => self.check_call_args(args, arg_order, state)?,
            Stmt::SystemTask { args, .. } => {
                for arg in args {
                    if let SystemTaskArg::Expr(expr) = arg {
                        self.check_expr(expr, state)?;
                    }
                }
            }
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.check_expr(expr, state)?;
                }
                state.reachable = false;
            }
            Stmt::Break => {
                if state.reachable {
                    exits.breaks.push(state.assigned.clone());
                }
                state.reachable = false;
            }
            Stmt::Continue => {
                if state.reachable {
                    exits.continues.push(state.assigned.clone());
                }
                state.reachable = false;
            }
            Stmt::DisableBlock(id) => {
                if state.reachable {
                    exits
                        .disables
                        .entry(*id)
                        .or_default()
                        .push(state.assigned.clone());
                }
                state.reachable = false;
            }
            Stmt::Block { id, body } => {
                let outer = exits.disables.remove(id);
                self.check_stmts(body, state, exits)?;
                if let Some(escaped) = exits.disables.remove(id) {
                    for assigned in escaped {
                        state.merge_from(&ConstFlowState {
                            assigned,
                            this_temps: HashSet::default(),
                            reachable: true,
                        });
                    }
                }
                if let Some(outer) = outer {
                    exits.disables.insert(*id, outer);
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                self.check_expr(condition, state)?;
                let mut then_state = state.clone();
                self.check_stmts(then_body, &mut then_state, exits)?;
                let mut else_state = state.clone();
                self.check_stmts(else_body, &mut else_state, exits)?;
                let mut merged = ConstFlowState::unreachable();
                merged.merge_from(&then_state);
                merged.merge_from(&else_state);
                *state = merged;
            }
            Stmt::Case {
                selector,
                items,
                default,
                ..
            } => {
                self.check_expr(selector, state)?;
                for item in items {
                    for label in &item.labels {
                        match label {
                            CaseLabel::Value(expr) => self.check_expr(expr, state)?,
                            CaseLabel::Range { low, high } => {
                                self.check_expr(low, state)?;
                                self.check_expr(high, state)?;
                            }
                        }
                    }
                }
                let mut merged = ConstFlowState::unreachable();
                for item in items {
                    let mut arm = state.clone();
                    self.check_stmts(&item.body, &mut arm, exits)?;
                    merged.merge_from(&arm);
                }
                if let Some(default) = default {
                    let mut arm = state.clone();
                    self.check_stmts(default, &mut arm, exits)?;
                    merged.merge_from(&arm);
                } else {
                    merged.merge_from(state);
                }
                *state = merged;
            }
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => {
                self.check_stmts(init, state, exits)?;
                if let LoopKind::Repeat(count) = kind {
                    self.check_expr(count, state)?;
                }
                let outer_breaks = std::mem::take(&mut exits.breaks);
                let outer_continues = std::mem::take(&mut exits.continues);
                let mut back =
                    self.check_loop_iteration(kind, condition.as_ref(), step, body, state, exits)?;
                // A second iteration is reachable whenever the loop body can
                // reach its back-edge; re-check with all assignments made in
                // the first iteration so assignments inside loops are rejected.
                if back.reachable && back.assigned != state.assigned {
                    let mut second_start = state.clone();
                    second_start.merge_from(&back);
                    back = self.check_loop_iteration(
                        kind,
                        condition.as_ref(),
                        step,
                        body,
                        &second_start,
                        exits,
                    )?;
                }
                let mut after = ConstFlowState::unreachable();
                match kind {
                    LoopKind::Forever | LoopKind::EventBlock => {}
                    LoopKind::DoWhile => after.merge_from(&back),
                    LoopKind::For | LoopKind::While | LoopKind::Repeat(_) => {
                        after.merge_from(state);
                        after.merge_from(&back);
                    }
                }
                for broke in std::mem::take(&mut exits.breaks) {
                    after.merge_from(&ConstFlowState {
                        assigned: broke,
                        this_temps: HashSet::default(),
                        reachable: true,
                    });
                }
                exits.breaks = outer_breaks;
                exits.continues = outer_continues;
                *state = after;
            }
            Stmt::Fork { branches, .. } => {
                for branch in branches {
                    let mut branch_state = ConstFlowState {
                        assigned: state.assigned.clone(),
                        this_temps: state.this_temps.clone(),
                        reachable: true,
                    };
                    self.check_stmts(branch, &mut branch_state, exits)?;
                    state.assigned.extend(branch_state.assigned);
                    state
                        .this_temps
                        .retain(|name| branch_state.this_temps.contains(name));
                }
            }
            Stmt::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                self.check_stmt(control, state, exits)?;
                self.check_stmt(assignment, state, exits)?;
            }
            Stmt::Postponed(stmts) => self.check_stmts(stmts, state, exits)?,
            Stmt::Delay { amount, .. } | Stmt::Wait(amount) => self.check_expr(amount, state)?,
            Stmt::WaitEvent(items) => {
                for item in items {
                    self.check_expr(&item.expr, state)?;
                    if let Some(iff) = &item.iff {
                        self.check_expr(iff, state)?;
                    }
                }
            }
            Stmt::WaitImplicit { .. }
            | Stmt::WaitFork
            | Stmt::DisableFork
            | Stmt::DeferActive
            | Stmt::AssertionRegion { .. } => {}
        }
        Ok(())
    }

    fn check_call_args(
        &self,
        args: &[Option<Expr>],
        arg_order: &[usize],
        state: &mut ConstFlowState,
    ) -> Converted<()> {
        if arg_order.is_empty() {
            for arg in args.iter().flatten() {
                self.check_expr(arg, state)?;
            }
        } else {
            for &index in arg_order {
                if let Some(Some(arg)) = args.get(index) {
                    self.check_expr(arg, state)?;
                }
            }
        }
        Ok(())
    }

    fn check_expr(&self, expr: &Expr, state: &mut ConstFlowState) -> Converted<()> {
        match expr {
            Expr::Ident(_) | Expr::Literal(_) => {}
            Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
                self.check_expr(expr, state)?;
            }
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                for part in parts {
                    self.check_expr(part, state)?;
                }
            }
            Expr::Binary { left, op, right } => {
                self.check_expr(left, state)?;
                if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
                    let mut right_state = state.clone();
                    self.check_expr(right, &mut right_state)?;
                    state.merge_from(&right_state);
                } else {
                    self.check_expr(right, state)?;
                }
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                self.check_expr(condition, state)?;
                let mut then_state = state.clone();
                self.check_expr(then_expr, &mut then_state)?;
                let mut else_state = state.clone();
                self.check_expr(else_expr, &mut else_state)?;
                let mut merged = ConstFlowState::unreachable();
                merged.merge_from(&then_state);
                merged.merge_from(&else_state);
                *state = merged;
            }
            Expr::Inside { expr, items } => {
                self.check_expr(expr, state)?;
                for item in items {
                    match item {
                        InsideItem::Value(value) => self.check_expr(value, state)?,
                        InsideItem::Range { low, high } => {
                            self.check_expr(low, state)?;
                            self.check_expr(high, state)?;
                        }
                    }
                }
            }
            Expr::Call {
                callee,
                args,
                arg_order,
            } => {
                self.check_call_args(args, arg_order, state)?;
                if let Callee::Object(op) = callee {
                    match op.as_ref() {
                        system_functions::ObjectOp::Store(field) => {
                            self.record_write(field, args.first().and_then(Option::as_ref), state)?;
                        }
                        system_functions::ObjectOp::Container { op, .. } if op.mutates() => {
                            if let Some(Some(Expr::Call {
                                callee: Callee::Object(load_op),
                                args: load_args,
                                ..
                            })) = args.first()
                                && let system_functions::ObjectOp::Load(field) = load_op.as_ref()
                            {
                                self.record_write(
                                    field,
                                    load_args.first().and_then(Option::as_ref),
                                    state,
                                )?;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The initializers of the properties of unpacked structure type that
    /// `class` declares before its property `position`.
    pub(super) fn aggregate_initializers(
        &mut self,
        class: &classes::Class,
        this: &str,
        position: usize,
    ) -> Converted<Vec<Stmt>> {
        let mut body = Vec::new();
        for aggregate in &class.aggregates {
            if aggregate.owner != class.name || aggregate.position != position {
                continue;
            }
            if let Some(initializer) = aggregate.initializer {
                body.extend(self.aggregate_store(
                    aggregate,
                    class,
                    Expr::Ident(this.to_owned()),
                    initializer,
                )?);
            } else if !class.aggregates.iter().any(|parent| {
                parent.owner == aggregate.owner
                    && parent.position == aggregate.position
                    && aggregate.name.starts_with(&format!("{}.", parent.name))
            }) {
                let structure = aggregate
                    .r#type
                    .unpacked_struct_in(&self.session.types)
                    .expect("an aggregate property");
                for leaf in structure.leaves() {
                    let Some(value) = &leaf.default else { continue };
                    let property = class
                        .property(&leaf.name(&aggregate.name))
                        .ok_or_else(|| unsupported("unpacked structure property member"))?;
                    // A fixed record array property gets a separate container
                    // in the constructor. Its layout already has the defaults.
                    if property.storage.is_some() {
                        continue;
                    }
                    body.push(Stmt::Eval(classes::object_call(
                        system_functions::ObjectOp::Store(property.field),
                        vec![Expr::Ident(this.to_owned()), value.clone()],
                    )));
                }
            }
        }
        Ok(body)
    }
}

pub(super) fn is_function(
    native: &celox_sv_syntax::Declarations,
    id: celox_sv_syntax::SubroutineId,
) -> bool {
    native.subroutine(id).kind == celox_sv_syntax::SubroutineKind::Function
}

/// The methods `methods` selects of class `name` as subroutines; with all
/// of them, an implicit constructor when the class declares none (IEEE
/// 1800-2023 8.7).
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_class(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration_env: &ConstEnv,
    type_aliases: &TypeAliases,
    item_dimensions: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    item: &generate::Item,
    methods: ClassMethods,
) -> Converted<Vec<Subroutine>> {
    let static_functions = methods == ClassMethods::StaticFunctions;
    if static_functions {
        let native = tree.declarations();
        if !classes::declared_methods(tree, session, name)?
            .into_iter()
            .any(|(id, is_static)| is_static && is_function(native, id))
        {
            return Ok(Vec::new());
        }
    }
    let outer_declaration_env = declaration_env;
    let outer_type_aliases = type_aliases;
    let outer_item_dimensions = item_dimensions;
    let outer_literals = literals;
    // Static methods lowered for constant evaluation run before
    // `specializations::collect` (and after `declare_scopes` invalidates
    // earlier specializations). Ensure a non-parameterized class has its
    // specialization built so `scope`/`body_scope` inherit its bases.
    if classes::specializations::lookup(session, name).is_none()
        && !session.class_specializations_frozen
        && classes::is_declared(tree, session, name)
        && !classes::is_parameterized(tree, session, name)
    {
        let _ = classes::specializations::specialize_if_ready(
            tree,
            session,
            name,
            &[],
            item_dimensions,
        );
    }
    // A specialization's methods see its parameters (IEEE 1800-2023 8.25).
    let (declaration_env, type_aliases) =
        classes::specializations::scope(session, name, declaration_env, type_aliases);
    let (declaration_env, type_aliases): (SharedEnv, SharedAliases) =
        (declaration_env.into(), type_aliases.into());
    let (item_dimensions, literals) =
        classes::specializations::body_scope(session, name, item_dimensions, literals);
    let (declaration_env, type_aliases, item_dimensions, literals) =
        (&declaration_env, &type_aliases, &item_dimensions, &literals);
    let class = match classes::class(tree, session, name, declaration_env, type_aliases) {
        Ok(class) => class,
        // An interface class that cannot be laid out has no subroutines; a
        // use of its handles reports why (IEEE 1800-2023 8.26).
        Err(error) if error.is_unsupported() && classes::is_interface(tree, session, name) => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };
    let mut subroutines = Vec::new();
    let mut constructor = false;
    // The methods share the work of entering the class's scope.
    let class_scope = ClassScope::new(tree, session, item_dimensions, state, &class);
    let class_scope = Some(&class_scope);
    let mut methods = classes::declared_methods(tree, session, name)?;
    // A method whose statics the file names is lowered before the others,
    // which may name them (see `static_references`).
    methods.sort_by_key(|&(id, _)| {
        let name =
            instances::normalize_identifier(&tree.declarations().subroutine(id).name.spelling);
        !static_references::named(tree, &name)
    });
    for (id, is_static) in methods {
        if static_functions && !(is_static && is_function(tree.declarations(), id)) {
            continue;
        }
        constructor |=
            tree.declarations().subroutine(id).kind == celox_sv_syntax::SubroutineKind::Constructor;
        subroutines.push(lower_subroutine(
            id,
            tree,
            session,
            declaration_env,
            type_aliases,
            item_dimensions,
            literals,
            state,
            item,
            Some(&class),
            None,
            class_scope,
        )?);
    }
    // The dispatchers, the constructor, `$cast` and the randomization
    // methods take or make an object.
    if static_functions {
        return Ok(subroutines);
    }
    for method in class.dispatched_methods() {
        let targets = classes::dispatch_targets(
            tree,
            session,
            name,
            &method.name,
            declaration_env,
            type_aliases,
        )?;
        subroutines.push(lower_subroutine(
            method.native,
            tree,
            session,
            declaration_env,
            type_aliases,
            item_dimensions,
            literals,
            state,
            item,
            Some(&class),
            Some(&targets),
            class_scope,
        )?);
    }
    if !constructor && !class.is_interface {
        let handle = classes::handle_type(tree, session, name)
            .ok_or_else(|| unsupported(format!("class `{name}`")))?;
        let ir_type = super::super::ir_type(
            session,
            &tree.functions,
            scoped_type(handle.clone(), declaration_env),
            &item.env,
        );
        let mut builder = BodyBuilder::new(
            tree,
            session,
            item_dimensions,
            state,
            system_functions::Body::Subroutine,
        );
        builder.automatic = true;
        builder.set_owner(item.name(&classes::Class::subroutine_name(name, "new")));
        let first_local = builder.state.locals.len();
        builder.push_scope();
        builder.enter_class_scope(&class);
        let this = builder.declare(classes::THIS, handle.clone());
        let result = builder.declare("new", handle);
        let base_arguments =
            classes::base_arguments(tree, builder.session, name).unwrap_or_default();
        let body = builder.constructor_prologue(&class, &this, &result, base_arguments)?;
        builder.pop_scope();
        builder.flush_locator_locals();
        let mut subroutine = Subroutine {
            name: item.name(&classes::Class::subroutine_name(name, "new")),
            is_task: false,
            automatic: true,
            automatic_locals: builder.state.locals[first_local..]
                .iter()
                .map(|local| local.name.clone())
                .collect(),
            result_leaves: Vec::new(),
            persistent_locals: Vec::new(),
            return_type: Some(ir_type.clone()),
            params: vec![SubroutineParam {
                name: this,
                source_name: classes::THIS.to_owned(),
                direction: ParamDirection::Input,
                r#type: ir_type,
                default: None,
                leaves: Vec::new(),
            }],
            return_var: Some(result),
            body,
            sensitivity_body: Vec::new(),
            class_member: true,
        };
        for stmt in &mut subroutine.body {
            qualify_stmt(item, stmt);
            substitute_stmt_constants(tree, builder.session, stmt, declaration_env, literals);
        }
        subroutines.push(subroutine);
    }
    subroutines.push(lower_cast(
        name,
        tree,
        session,
        declaration_env,
        type_aliases,
        item_dimensions,
        state,
        item,
    )?);
    subroutines.extend(randomization::lower(
        &class,
        tree,
        session,
        item_dimensions,
        state,
        item,
    )?);
    // The covergroups the class itself embeds (IEEE 1800-2023 19.4); a
    // derived class calls those of its bases.
    for model in class
        .covergroups
        .iter()
        .filter(|model| model.owner.as_deref() == Some(name))
    {
        let locals = state.locals.len();
        match covergroup_subroutines::lower(
            model,
            tree,
            session,
            declaration_env,
            item_dimensions,
            literals,
            Some(covergroup_subroutines::OuterScope {
                declaration_env: outer_declaration_env,
                type_aliases: outer_type_aliases,
                item_dimensions: outer_item_dimensions,
                literals: outer_literals,
            }),
            state,
            item,
            Some(&class),
            true,
            true,
        ) {
            Ok(lowered) => subroutines.extend(lowered),
            Err(error)
                if error.is_unsupported() && !session.covergroup_requests.contains(&model.name) =>
            {
                state.locals.truncate(locals);
                let mut rejected = (**model).clone();
                rejected.rejection = Some(crate::ast::covergroups::rejected(error));
                session
                    .covergroups
                    .insert(rejected.name.clone(), Arc::new(rejected));
            }
            Err(error) => return Err(crate::ast::covergroups::rejected(error)),
        }
    }
    Ok(subroutines)
}

/// The formals of [`classes::Class::cast_name`].
pub(in crate::ast) const CAST_DESTINATION: &str = "destination";
pub(in crate::ast) const CAST_SOURCE: &str = "source";

/// The subroutine `$cast` to a variable of class `name` calls: it assigns
/// the source handle to the destination and returns 1 when the source is
/// `null` or its object's class derives from or implements the class, and
/// otherwise returns 0 (IEEE 1800-2023 8.16).
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_cast(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration_env: &ConstEnv,
    type_aliases: &TypeAliases,
    item_dimensions: &PackedDimensions,
    state: &mut BodyState<'_>,
    item: &generate::Item,
) -> Converted<Subroutine> {
    let handle = classes::handle_type(tree, session, name)
        .ok_or_else(|| unsupported(format!("class `{name}`")))?;
    let ir_handle = super::super::ir_type(
        session,
        &tree.functions,
        scoped_type(handle.clone(), declaration_env),
        &item.env,
    );
    let int = semantic_types::bound_builtin(&mut session.types, &tree.functions, int_type());
    let ir_int = super::super::ir_type(session, &tree.functions, int, &item.env);
    let mut labels = vec![0];
    labels.extend(classes::cast_targets(
        tree,
        session,
        name,
        declaration_env,
        type_aliases,
    )?);
    let mut builder = BodyBuilder::new(
        tree,
        session,
        item_dimensions,
        state,
        system_functions::Body::Subroutine,
    );
    builder.automatic = true;
    builder.set_owner(item.name(&classes::Class::cast_name(name)));
    let first_local = builder.state.locals.len();
    builder.push_scope();
    let destination = builder.declare(CAST_DESTINATION, handle.clone());
    let source = builder.declare(CAST_SOURCE, handle);
    let result = builder.declare("$cast", int_type());
    builder.pop_scope();
    let assign = |lhs: &str, rhs: Expr| Stmt::Assign {
        lhs: LValue::Ident(lhs.to_owned()),
        rhs,
        nonblocking: false,
    };
    let mut subroutine = Subroutine {
        name: item.name(&classes::Class::cast_name(name)),
        is_task: false,
        automatic: true,
        automatic_locals: builder.state.locals[first_local..]
            .iter()
            .map(|local| local.name.clone())
            .collect(),
        result_leaves: Vec::new(),
        persistent_locals: Vec::new(),
        return_type: Some(ir_int),
        params: vec![
            SubroutineParam {
                name: destination.clone(),
                source_name: CAST_DESTINATION.to_owned(),
                direction: ParamDirection::Inout,
                r#type: ir_handle.clone(),
                default: None,
                leaves: Vec::new(),
            },
            SubroutineParam {
                name: source.clone(),
                source_name: CAST_SOURCE.to_owned(),
                direction: ParamDirection::Input,
                r#type: ir_handle,
                default: None,
                leaves: Vec::new(),
            },
        ],
        return_var: Some(result.clone()),
        body: vec![Stmt::Case {
            kind: CaseKind::Exact,
            selector: classes::object_call(
                system_functions::ObjectOp::ClassOf,
                vec![Expr::Ident(source.clone())],
            ),
            items: vec![CaseItemBase {
                labels: labels
                    .iter()
                    .map(|id| CaseLabel::Value(Expr::Literal(format!("32'd{id}"))))
                    .collect(),
                body: vec![
                    assign(&destination, Expr::Ident(source)),
                    assign(&result, Expr::Literal("1".into())),
                ],
            }],
            default: Some(vec![assign(&result, Expr::Literal("0".into()))]),
        }],
        sensitivity_body: Vec::new(),
        class_member: true,
    };
    for stmt in &mut subroutine.body {
        qualify_stmt(item, stmt);
    }
    Ok(subroutine)
}
