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
    const_env: &ConstEnv,
    functions: &const_functions::ConstantFunctions,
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
    let mut locals = HashSet::default();
    for section in sections {
        collect_local_names(section, &mut locals);
    }
    let checker = ConstChecker {
        this,
        const_fields,
        const_env,
        functions,
        locals,
    };
    let mut state = ConstFlowState::empty();
    let mut exits = ConstExits::default();
    for section in sections {
        checker.check_stmts(section, &mut state, &mut exits)?;
    }
    Ok(())
}

fn collect_local_names(stmts: &[Stmt], locals: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Local { name, .. } => {
                locals.insert(name.clone());
            }
            Stmt::Assign { lhs, .. }
            | Stmt::ProceduralAssign { lhs, .. }
            | Stmt::Force { lhs, .. }
            | Stmt::ForceStore { lhs, .. }
            | Stmt::Deassign { lhs }
            | Stmt::Release { lhs, .. } => {
                locals.insert(lhs.name().to_owned());
            }
            Stmt::AssignConcat { parts, .. } => {
                for part in parts {
                    locals.insert(part.name().to_owned());
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_local_names(then_body, locals);
                collect_local_names(else_body, locals);
            }
            Stmt::Case { items, default, .. } => {
                for item in items {
                    collect_local_names(&item.body, locals);
                }
                if let Some(default) = default {
                    collect_local_names(default, locals);
                }
            }
            Stmt::Loop {
                init, step, body, ..
            } => {
                collect_local_names(init, locals);
                collect_local_names(step, locals);
                collect_local_names(body, locals);
            }
            Stmt::Fork { branches, .. } => {
                for branch in branches {
                    collect_local_names(branch, locals);
                }
            }
            Stmt::Block { body, .. } | Stmt::Postponed(body) => collect_local_names(body, locals),
            Stmt::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                collect_local_names(std::slice::from_ref(control.as_ref()), locals);
                collect_local_names(std::slice::from_ref(assignment.as_ref()), locals);
            }
            Stmt::Eval(_)
            | Stmt::Call { .. }
            | Stmt::SystemTask { .. }
            | Stmt::Return(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::DisableBlock(_)
            | Stmt::Delay { .. }
            | Stmt::Wait(_)
            | Stmt::WaitEvent(_)
            | Stmt::WaitImplicit { .. }
            | Stmt::WaitFork
            | Stmt::DisableFork
            | Stmt::DeferActive
            | Stmt::AssertionRegion { .. } => {}
        }
    }
}

fn stmts_may_modify_var(stmts: &[Stmt], var: &str) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Assign { lhs, .. }
        | Stmt::ProceduralAssign { lhs, .. }
        | Stmt::Force { lhs, .. }
        | Stmt::ForceStore { lhs, .. }
        | Stmt::Deassign { lhs }
        | Stmt::Release { lhs, .. } => lhs.name() == var,
        Stmt::AssignConcat { parts, .. } => parts.iter().any(|part| part.name() == var),
        Stmt::Local { name, .. } => name == var,
        // Calls may pass `var` by `ref`, `output`, or `inout`.
        Stmt::Call { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => stmts_may_modify_var(then_body, var) || stmts_may_modify_var(else_body, var),
        Stmt::Case { items, default, .. } => {
            items
                .iter()
                .any(|item| stmts_may_modify_var(&item.body, var))
                || default
                    .as_deref()
                    .is_some_and(|body| stmts_may_modify_var(body, var))
        }
        Stmt::Loop {
            init, step, body, ..
        } => {
            stmts_may_modify_var(init, var)
                || stmts_may_modify_var(step, var)
                || stmts_may_modify_var(body, var)
        }
        Stmt::Fork { branches, .. } => branches
            .iter()
            .any(|branch| stmts_may_modify_var(branch, var)),
        Stmt::Block { body, .. } | Stmt::Postponed(body) => stmts_may_modify_var(body, var),
        Stmt::DelayedNonblocking {
            control,
            assignment,
            ..
        } => {
            stmts_may_modify_var(std::slice::from_ref(control.as_ref()), var)
                || stmts_may_modify_var(std::slice::from_ref(assignment.as_ref()), var)
        }
        Stmt::Eval(expr) => expr_calls_subroutine(expr),
        Stmt::SystemTask { .. }
        | Stmt::Return(_)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::DisableBlock(_)
        | Stmt::Delay { .. }
        | Stmt::Wait(_)
        | Stmt::WaitEvent(_)
        | Stmt::WaitImplicit { .. }
        | Stmt::WaitFork
        | Stmt::DisableFork
        | Stmt::DeferActive
        | Stmt::AssertionRegion { .. } => false,
    })
}

fn expr_calls_subroutine(expr: &Expr) -> bool {
    match expr {
        Expr::Call { callee, args, .. } => {
            matches!(callee, Callee::Subroutine(_))
                || args.iter().flatten().any(expr_calls_subroutine)
        }
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            expr_calls_subroutine(expr)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            parts.iter().any(expr_calls_subroutine)
        }
        Expr::Binary { left, right, .. } => {
            expr_calls_subroutine(left) || expr_calls_subroutine(right)
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_calls_subroutine(condition)
                || expr_calls_subroutine(then_expr)
                || expr_calls_subroutine(else_expr)
        }
        Expr::Inside { expr, items } => {
            expr_calls_subroutine(expr)
                || items.iter().any(|item| match item {
                    InsideItem::Value(v) => expr_calls_subroutine(v),
                    InsideItem::Range { low, high } => {
                        expr_calls_subroutine(low) || expr_calls_subroutine(high)
                    }
                })
        }
        Expr::Ident(_) | Expr::Literal(_) => false,
    }
}

#[derive(Clone, PartialEq, Eq)]
struct PathPred {
    /// Canonical pure condition expression with outer logical negation removed.
    atom: Expr,
    /// Whether `atom` holds as true (`true`) or false (`false`).
    truth: bool,
}

impl PathPred {
    fn from_expr(expr: &Expr) -> Option<Self> {
        let mut current = expr;
        let mut truth = true;
        loop {
            match current {
                Expr::Unary {
                    op: UnaryOp::LogicNot,
                    expr: inner,
                } => {
                    truth = !truth;
                    current = inner;
                }
                Expr::Unary {
                    op: UnaryOp::Plus | UnaryOp::ToTwoState,
                    expr: inner,
                } => {
                    current = inner;
                }
                Expr::Binary {
                    left,
                    op: BinaryOp::Ne,
                    right,
                } => {
                    truth = !truth;
                    let atom = Expr::Binary {
                        left: left.clone(),
                        op: BinaryOp::Eq,
                        right: right.clone(),
                    };
                    return expr_is_pure_predicate(&atom).then_some(Self { atom, truth });
                }
                Expr::Binary {
                    left,
                    op: BinaryOp::NeCase,
                    right,
                } => {
                    truth = !truth;
                    let atom = Expr::Binary {
                        left: left.clone(),
                        op: BinaryOp::EqCase,
                        right: right.clone(),
                    };
                    return expr_is_pure_predicate(&atom).then_some(Self { atom, truth });
                }
                _ => {
                    return expr_is_pure_predicate(current).then(|| Self {
                        atom: current.clone(),
                        truth,
                    });
                }
            }
        }
    }

    fn negated(&self) -> Self {
        Self {
            atom: self.atom.clone(),
            truth: !self.truth,
        }
    }

    fn references_ident(&self, ident: &str) -> bool {
        expr_reads_ident(&self.atom, ident)
    }

    fn references_object_state(&self) -> bool {
        expr_reads_object(&self.atom)
    }
}

fn expr_is_pure_predicate(expr: &Expr) -> bool {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => true,
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            expr_is_pure_predicate(expr)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            parts.iter().all(expr_is_pure_predicate)
        }
        Expr::Binary { left, right, .. } => {
            expr_is_pure_predicate(left) && expr_is_pure_predicate(right)
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_is_pure_predicate(condition)
                && expr_is_pure_predicate(then_expr)
                && expr_is_pure_predicate(else_expr)
        }
        Expr::Inside { expr, items } => {
            expr_is_pure_predicate(expr)
                && items.iter().all(|item| match item {
                    InsideItem::Value(v) => expr_is_pure_predicate(v),
                    InsideItem::Range { low, high } => {
                        expr_is_pure_predicate(low) && expr_is_pure_predicate(high)
                    }
                })
        }
        Expr::Call { callee, args, .. } => {
            matches!(
                callee,
                Callee::Object(op) if matches!(op.as_ref(), system_functions::ObjectOp::Load(_))
            ) && args.iter().flatten().all(expr_is_pure_predicate)
        }
    }
}

fn expr_reads_ident(expr: &Expr, ident: &str) -> bool {
    match expr {
        Expr::Ident(name) => name == ident,
        Expr::Literal(_) => false,
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            expr_reads_ident(expr, ident)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            parts.iter().any(|part| expr_reads_ident(part, ident))
        }
        Expr::Binary { left, right, .. } => {
            expr_reads_ident(left, ident) || expr_reads_ident(right, ident)
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_reads_ident(condition, ident)
                || expr_reads_ident(then_expr, ident)
                || expr_reads_ident(else_expr, ident)
        }
        Expr::Inside { expr, items } => {
            expr_reads_ident(expr, ident)
                || items.iter().any(|item| match item {
                    InsideItem::Value(v) => expr_reads_ident(v, ident),
                    InsideItem::Range { low, high } => {
                        expr_reads_ident(low, ident) || expr_reads_ident(high, ident)
                    }
                })
        }
        Expr::Call { args, .. } => args
            .iter()
            .flatten()
            .any(|arg| expr_reads_ident(arg, ident)),
    }
}

fn expr_reads_object(expr: &Expr) -> bool {
    match expr {
        Expr::Call { callee, args, .. } => {
            matches!(callee, Callee::Object(_)) || args.iter().flatten().any(expr_reads_object)
        }
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            expr_reads_object(expr)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            parts.iter().any(expr_reads_object)
        }
        Expr::Binary { left, right, .. } => expr_reads_object(left) || expr_reads_object(right),
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_reads_object(condition)
                || expr_reads_object(then_expr)
                || expr_reads_object(else_expr)
        }
        Expr::Inside { expr, items } => {
            expr_reads_object(expr)
                || items.iter().any(|item| match item {
                    InsideItem::Value(v) => expr_reads_object(v),
                    InsideItem::Range { low, high } => {
                        expr_reads_object(low) || expr_reads_object(high)
                    }
                })
        }
        Expr::Ident(_) | Expr::Literal(_) => false,
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum ConstWriteTarget {
    /// Whole-property store (`this.k = ...`, `this.m = '{...}`).
    Whole(usize),
    /// Container element write (`this.m[0] = ...`) at constant index chain.
    Element(usize, Vec<i128>),
    /// Dynamic-index or in-place container mutation (`this.m[i] = ...`, `this.q.push_back(...)`).
    Partial(usize),
}

impl ConstWriteTarget {
    fn property_index(&self) -> usize {
        match self {
            Self::Whole(index) | Self::Element(index, _) | Self::Partial(index) => *index,
        }
    }

    /// True when a prior write to `self` makes a subsequent write to `other`
    /// a duplicate write of the same property or element.
    fn conflicts_with(&self, other: &Self) -> bool {
        if self.property_index() != other.property_index() {
            return false;
        }
        match (self, other) {
            (Self::Whole(_), _) | (_, Self::Whole(_)) => true,
            (Self::Element(_, a), Self::Element(_, b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone)]
struct ConstFlowState {
    /// Targets of own uninitialized `const` properties definitely written on
    /// every path reaching this point.
    must_assigned: HashSet<ConstWriteTarget>,
    /// Pure path predicates under which a target (not yet subsumed by
    /// `must_assigned`) has already been definitely written.
    assigned_under: HashMap<ConstWriteTarget, Vec<PathPred>>,
    /// Pure predicates known to hold along the current path.
    active_preds: Vec<PathPred>,
    /// Synthetic saved-operand temporaries (`update%...`) known to hold `this`.
    this_temps: HashSet<String>,
    reachable: bool,
}

impl ConstFlowState {
    fn empty() -> Self {
        Self {
            must_assigned: HashSet::default(),
            assigned_under: HashMap::default(),
            active_preds: Vec::new(),
            this_temps: HashSet::default(),
            reachable: true,
        }
    }

    fn unreachable() -> Self {
        Self {
            must_assigned: HashSet::default(),
            assigned_under: HashMap::default(),
            active_preds: Vec::new(),
            this_temps: HashSet::default(),
            reachable: false,
        }
    }

    fn assume(&mut self, pred: PathPred) {
        if !self.active_preds.contains(&pred) {
            self.active_preds.push(pred);
        }
    }

    fn invalidate_ident(&mut self, ident: &str) {
        self.active_preds
            .retain(|pred| !pred.references_ident(ident));
        for preds in self.assigned_under.values_mut() {
            preds.retain(|pred| !pred.references_ident(ident));
        }
        self.assigned_under.retain(|_, preds| !preds.is_empty());
    }

    fn invalidate_object_state(&mut self) {
        self.active_preds
            .retain(|pred| !pred.references_object_state());
        for preds in self.assigned_under.values_mut() {
            preds.retain(|pred| !pred.references_object_state());
        }
        self.assigned_under.retain(|_, preds| !preds.is_empty());
    }

    fn invalidate_all_preds(&mut self) {
        self.active_preds.clear();
        self.assigned_under.clear();
    }

    fn is_subsumed_in_must(must: &HashSet<ConstWriteTarget>, target: &ConstWriteTarget) -> bool {
        must.contains(target) || must.contains(&ConstWriteTarget::Whole(target.property_index()))
    }

    fn has_definite_conflict(&self, target: &ConstWriteTarget) -> bool {
        if self
            .must_assigned
            .iter()
            .any(|existing| existing.conflicts_with(target))
        {
            return true;
        }
        self.assigned_under.iter().any(|(existing, preds)| {
            existing.conflicts_with(target)
                && preds.iter().any(|pred| self.active_preds.contains(pred))
        })
    }

    fn record_assigned(&mut self, target: ConstWriteTarget) {
        if let ConstWriteTarget::Whole(index) = target {
            self.must_assigned.retain(|t| t.property_index() != index);
            self.assigned_under
                .retain(|t, _| t.property_index() != index);
        } else {
            self.assigned_under.remove(&target);
        }
        self.must_assigned.insert(target);
    }

    fn add_guarded(&mut self, target: ConstWriteTarget, pred: PathPred) {
        if Self::is_subsumed_in_must(&self.must_assigned, &target) {
            return;
        }
        let preds = self.assigned_under.entry(target.clone()).or_default();
        if preds.contains(&pred.negated()) {
            self.record_assigned(target);
            return;
        }
        if !preds.contains(&pred) {
            preds.push(pred);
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
        let prev_self_must = self.must_assigned.clone();
        let mut merged_must = HashSet::default();
        for target in &prev_self_must {
            if Self::is_subsumed_in_must(&other.must_assigned, target) {
                merged_must.insert(target.clone());
            }
        }
        for target in &other.must_assigned {
            if Self::is_subsumed_in_must(&prev_self_must, target) {
                merged_must.insert(target.clone());
            }
        }
        // Drop finer targets if the whole property is in `merged_must`.
        let whole_indices: HashSet<usize> = merged_must
            .iter()
            .filter_map(|target| match target {
                ConstWriteTarget::Whole(index) => Some(*index),
                _ => None,
            })
            .collect();
        merged_must.retain(|target| {
            matches!(target, ConstWriteTarget::Whole(_))
                || !whole_indices.contains(&target.property_index())
        });
        self.must_assigned = merged_must;
        self.active_preds
            .retain(|pred| other.active_preds.contains(pred));
        self.this_temps
            .retain(|name| other.this_temps.contains(name));
        let keys: HashSet<ConstWriteTarget> = self
            .assigned_under
            .keys()
            .chain(other.assigned_under.keys())
            .filter(|target| !Self::is_subsumed_in_must(&self.must_assigned, target))
            .cloned()
            .collect();
        let mut merged_under = HashMap::default();
        for target in keys {
            let mut kept = Vec::new();
            if Self::is_subsumed_in_must(&prev_self_must, &target) {
                if let Some(other_preds) = other.assigned_under.get(&target) {
                    kept.extend(other_preds.iter().cloned());
                }
            } else if Self::is_subsumed_in_must(&other.must_assigned, &target) {
                if let Some(self_preds) = self.assigned_under.get(&target) {
                    kept.extend(self_preds.iter().cloned());
                }
            } else if let (Some(self_preds), Some(other_preds)) = (
                self.assigned_under.get(&target),
                other.assigned_under.get(&target),
            ) {
                for pred in self_preds {
                    if other_preds.contains(pred) && !kept.contains(pred) {
                        kept.push(pred.clone());
                    }
                }
            }
            if !kept.is_empty() {
                merged_under.insert(target, kept);
            }
        }
        self.assigned_under = merged_under;
    }

    fn merge_conditional(then_state: &Self, else_state: &Self, pred: Option<&PathPred>) -> Self {
        let mut merged = Self::unreachable();
        merged.merge_from(then_state);
        merged.merge_from(else_state);
        if then_state.reachable
            && else_state.reachable
            && let Some(pred) = pred
        {
            if then_state.active_preds.contains(pred) {
                for target in &then_state.must_assigned {
                    if !Self::is_subsumed_in_must(&merged.must_assigned, target) {
                        merged.add_guarded(target.clone(), pred.clone());
                    }
                }
            }
            let negated = pred.negated();
            if else_state.active_preds.contains(&negated) {
                for target in &else_state.must_assigned {
                    if !Self::is_subsumed_in_must(&merged.must_assigned, target) {
                        merged.add_guarded(target.clone(), negated.clone());
                    }
                }
            }
        }
        merged
    }
}

#[derive(Default)]
struct ConstExits {
    breaks: Vec<ConstFlowState>,
    continues: Vec<ConstFlowState>,
    disables: HashMap<u64, Vec<ConstFlowState>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoopIterations {
    /// The loop body never executes (`repeat (0)`, `while (0)`, `for (...; 0; ...)`).
    Zero,
    /// The loop body executes at most once and always starts its first iteration
    /// (`repeat (1)`, `do ... while (0)`, single-iteration counted `for`).
    Once,
    /// The loop body may execute multiple iterations.
    Multiple {
        may_skip: bool,
        may_exit_naturally: bool,
    },
}

struct ConstChecker<'a> {
    this: &'a str,
    const_fields: HashMap<system_functions::ObjectField, (&'a classes::Property, usize)>,
    const_env: &'a ConstEnv,
    functions: &'a const_functions::ConstantFunctions,
    locals: HashSet<String>,
}

impl ConstChecker<'_> {
    fn pure_const_expr(&self, expr: &Expr, bound_var: Option<(&str, i128)>) -> Option<ConstExpr> {
        match expr {
            Expr::Literal(text) => Some(ConstExpr::Literal(text.clone())),
            Expr::Ident(name) => {
                if let Some((var, value)) = bound_var
                    && name == var
                {
                    return Some(parameters::const_expr_from_i128(value));
                }
                if !self.locals.contains(name) && self.const_env.contains_key(name) {
                    Some(ConstExpr::Ident(name.clone()))
                } else {
                    None
                }
            }
            Expr::Resize {
                expr,
                width,
                signed,
            } => Some(ConstExpr::Resize {
                expr: Box::new(self.pure_const_expr(expr, bound_var)?),
                width: *width,
                signed: *signed,
            }),
            Expr::Unary { op, expr } => Some(ConstExpr::Unary {
                op: *op,
                expr: Box::new(self.pure_const_expr(expr, bound_var)?),
            }),
            Expr::Binary { left, op, right } => Some(ConstExpr::Binary {
                left: Box::new(self.pure_const_expr(left, bound_var)?),
                op: *op,
                right: Box::new(self.pure_const_expr(right, bound_var)?),
            }),
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Some(ConstExpr::Mux {
                condition: Box::new(self.pure_const_expr(condition, bound_var)?),
                then_expr: Box::new(self.pure_const_expr(then_expr, bound_var)?),
                else_expr: Box::new(self.pure_const_expr(else_expr, bound_var)?),
            }),
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => {
                if msb == lsb {
                    Some(ConstExpr::Select {
                        expr: Box::new(self.pure_const_expr(expr, bound_var)?),
                        bit: Box::new(msb.clone()),
                    })
                } else {
                    Some(ConstExpr::SelectRange {
                        expr: Box::new(self.pure_const_expr(expr, bound_var)?),
                        msb: Box::new(msb.clone()),
                        lsb: Box::new(lsb.clone()),
                        signed: *signed,
                    })
                }
            }
            _ => None,
        }
    }

    fn const_int(&self, expr: &Expr, bound_var: Option<(&str, i128)>) -> Option<i128> {
        let const_expr = self.pure_const_expr(expr, bound_var)?;
        constants::eval_ast_const_expr(self.functions, &const_expr, self.const_env)
    }

    fn const_truth(&self, expr: &Expr, bound_var: Option<(&str, i128)>) -> Option<bool> {
        self.const_int(expr, bound_var).map(|value| value != 0)
    }

    fn counted_for_iterations(
        &self,
        init: &[Stmt],
        condition: &Expr,
        step: &[Stmt],
        body: &[Stmt],
    ) -> Option<LoopIterations> {
        let (var, init_expr) = match init.last()? {
            Stmt::Local {
                name,
                init: Some(expr),
            } => (name.as_str(), expr),
            Stmt::Assign {
                lhs: LValue::Ident(name),
                rhs,
                ..
            } => (name.as_str(), rhs),
            _ => return None,
        };
        let initial = self.const_int(init_expr, None)?;
        if !self.const_truth(condition, Some((var, initial)))? {
            return Some(LoopIterations::Zero);
        }
        if stmts_may_modify_var(body, var) {
            return None;
        }
        let mut next_expr = None;
        for stmt in step {
            match stmt {
                Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs,
                    ..
                } if name == var => {
                    if next_expr.is_some() {
                        return None;
                    }
                    next_expr = Some(rhs);
                }
                Stmt::Local { name, .. } if name != var => {}
                Stmt::Eval(_) => {}
                _ => return None,
            }
        }
        let next_value = self.const_int(next_expr?, Some((var, initial)))?;
        if !self.const_truth(condition, Some((var, next_value)))? {
            return Some(LoopIterations::Once);
        }
        None
    }

    fn loop_iterations(
        &self,
        kind: &LoopKind<Expr>,
        init: &[Stmt],
        condition: Option<&Expr>,
        step: &[Stmt],
        body: &[Stmt],
    ) -> LoopIterations {
        match kind {
            LoopKind::Forever | LoopKind::EventBlock => LoopIterations::Multiple {
                may_skip: false,
                may_exit_naturally: false,
            },
            LoopKind::Repeat(count) => match self.const_int(count, None) {
                Some(n) if n <= 0 => LoopIterations::Zero,
                Some(1) => LoopIterations::Once,
                Some(_) => LoopIterations::Multiple {
                    may_skip: false,
                    may_exit_naturally: true,
                },
                None => LoopIterations::Multiple {
                    may_skip: true,
                    may_exit_naturally: true,
                },
            },
            LoopKind::DoWhile => match condition.and_then(|c| self.const_truth(c, None)) {
                Some(false) => LoopIterations::Once,
                Some(true) => LoopIterations::Multiple {
                    may_skip: false,
                    may_exit_naturally: false,
                },
                None => LoopIterations::Multiple {
                    may_skip: false,
                    may_exit_naturally: true,
                },
            },
            LoopKind::While => match condition.and_then(|c| self.const_truth(c, None)) {
                Some(false) => LoopIterations::Zero,
                Some(true) => LoopIterations::Multiple {
                    may_skip: false,
                    may_exit_naturally: false,
                },
                None => LoopIterations::Multiple {
                    may_skip: true,
                    may_exit_naturally: true,
                },
            },
            LoopKind::For => match condition.and_then(|c| self.const_truth(c, None)) {
                Some(false) => LoopIterations::Zero,
                Some(true) => LoopIterations::Multiple {
                    may_skip: false,
                    may_exit_naturally: false,
                },
                None => condition
                    .and_then(|c| self.counted_for_iterations(init, c, step, body))
                    .unwrap_or(LoopIterations::Multiple {
                        may_skip: true,
                        may_exit_naturally: true,
                    }),
            },
        }
    }
    fn is_this(&self, receiver: Option<&Expr>, state: &ConstFlowState) -> bool {
        matches!(
            receiver,
            Some(Expr::Ident(name)) if name == self.this || state.this_temps.contains(name)
        )
    }

    fn const_index(&self, mut expr: &Expr) -> Option<i128> {
        loop {
            match expr {
                Expr::Resize { expr: inner, .. } => expr = inner,
                Expr::Call {
                    callee: Callee::Object(op),
                    args,
                    ..
                } if matches!(
                    op.as_ref(),
                    system_functions::ObjectOp::Container {
                        op: system_functions::ContainerOp::Position { .. },
                        ..
                    }
                ) =>
                {
                    expr = args.first()?.as_ref()?;
                }
                _ => return self.const_int(expr, None),
            }
        }
    }

    fn container_root<'a>(
        &self,
        mut expr: &'a Expr,
        set_index: Option<&'a Expr>,
    ) -> Option<(
        &'a system_functions::ObjectField,
        Option<&'a Expr>,
        Option<Vec<i128>>,
    )> {
        let mut indices = set_index.map(|idx| self.const_index(idx).map(|value| vec![value]));
        loop {
            let Expr::Call {
                callee: Callee::Object(op),
                args,
                ..
            } = expr
            else {
                return None;
            };
            match op.as_ref() {
                system_functions::ObjectOp::Load(field) => {
                    let const_indices = indices.flatten().map(|mut values| {
                        values.reverse();
                        values
                    });
                    return Some((field, args.first().and_then(Option::as_ref), const_indices));
                }
                system_functions::ObjectOp::Container {
                    op: system_functions::ContainerOp::Get,
                    ..
                } => {
                    if let Some(Some(values)) = &mut indices {
                        if let Some(value) = args
                            .get(1)
                            .and_then(Option::as_ref)
                            .and_then(|idx| self.const_index(idx))
                        {
                            values.push(value);
                        } else {
                            indices = Some(None);
                        }
                    }
                    expr = args.first()?.as_ref()?;
                }
                _ => return None,
            }
        }
    }

    fn record_write(
        &self,
        field: &system_functions::ObjectField,
        receiver: Option<&Expr>,
        target: impl FnOnce(usize) -> ConstWriteTarget,
        state: &mut ConstFlowState,
    ) -> Converted<()> {
        if let Some(&(property, index)) = self.const_fields.get(field) {
            let target = target(index);
            if !self.is_this(receiver, state) || state.has_definite_conflict(&target) {
                return Err(AnalyzerError::ConstPropertyAssignment {
                    owner: property.owner.clone(),
                    name: property.name.clone(),
                });
            }
            state.record_assigned(target);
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
            iter.merge_from(&continued);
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
                let target = lhs.name();
                state.invalidate_ident(target);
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
                    state.this_temps.remove(target);
                }
            }
            Stmt::AssignConcat { parts, rhs, .. } => {
                self.check_expr(rhs, state)?;
                for part in parts {
                    let target = part.name();
                    state.invalidate_ident(target);
                    state.this_temps.remove(target);
                }
            }
            Stmt::ProceduralAssign { lhs, rhs }
            | Stmt::Force { lhs, rhs, .. }
            | Stmt::ForceStore { lhs, rhs } => {
                self.check_expr(rhs, state)?;
                let target = lhs.name();
                state.invalidate_ident(target);
                state.this_temps.remove(target);
            }
            Stmt::Deassign { lhs } | Stmt::Release { lhs, .. } => {
                let target = lhs.name();
                state.invalidate_ident(target);
                state.this_temps.remove(target);
            }
            Stmt::Local { name, init } => {
                if let Some(expr) = init {
                    self.check_expr(expr, state)?;
                }
                state.invalidate_ident(name);
                state.this_temps.remove(name);
            }
            Stmt::Eval(expr) => self.check_expr(expr, state)?,
            Stmt::Call {
                args, arg_order, ..
            } => {
                self.check_call_args(args, arg_order, state)?;
                state.invalidate_all_preds();
            }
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
                    exits.breaks.push(state.clone());
                }
                state.reachable = false;
            }
            Stmt::Continue => {
                if state.reachable {
                    exits.continues.push(state.clone());
                }
                state.reachable = false;
            }
            Stmt::DisableBlock(id) => {
                if state.reachable {
                    exits.disables.entry(*id).or_default().push(state.clone());
                }
                state.reachable = false;
            }
            Stmt::Block { id, body } => {
                let outer = exits.disables.remove(id);
                self.check_stmts(body, state, exits)?;
                if let Some(escaped) = exits.disables.remove(id) {
                    for escaped_state in escaped {
                        state.merge_from(&escaped_state);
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
                match self.const_truth(condition, None) {
                    Some(true) => {
                        self.check_stmts(then_body, state, exits)?;
                        let mut dead_state = ConstFlowState::empty();
                        let mut dead_exits = ConstExits::default();
                        self.check_stmts(else_body, &mut dead_state, &mut dead_exits)?;
                    }
                    Some(false) => {
                        let mut dead_state = ConstFlowState::empty();
                        let mut dead_exits = ConstExits::default();
                        self.check_stmts(then_body, &mut dead_state, &mut dead_exits)?;
                        self.check_stmts(else_body, state, exits)?;
                    }
                    None => {
                        let pred = PathPred::from_expr(condition);
                        let mut then_state = state.clone();
                        if let Some(pred) = &pred {
                            then_state.assume(pred.clone());
                        }
                        self.check_stmts(then_body, &mut then_state, exits)?;
                        let mut else_state = state.clone();
                        if let Some(pred) = &pred {
                            else_state.assume(pred.negated());
                        }
                        self.check_stmts(else_body, &mut else_state, exits)?;
                        *state = ConstFlowState::merge_conditional(
                            &then_state,
                            &else_state,
                            pred.as_ref(),
                        );
                    }
                }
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
                let iterations = self.loop_iterations(kind, init, condition.as_ref(), step, body);
                if iterations == LoopIterations::Zero {
                    if !matches!(kind, LoopKind::DoWhile)
                        && let Some(cond) = condition
                    {
                        self.check_expr(cond, state)?;
                    }
                    let mut dead_state = ConstFlowState::empty();
                    let mut dead_exits = ConstExits::default();
                    self.check_stmts(body, &mut dead_state, &mut dead_exits)?;
                    self.check_stmts(step, &mut dead_state, &mut dead_exits)?;
                    return Ok(());
                }
                let outer_breaks = std::mem::take(&mut exits.breaks);
                let outer_continues = std::mem::take(&mut exits.continues);
                let mut back =
                    self.check_loop_iteration(kind, condition.as_ref(), step, body, state, exits)?;
                // A second iteration is reachable only when the loop can iterate
                // more than once and the body definitely assigns a new `const`
                // property along its back-edge.
                if let LoopIterations::Multiple { .. } = iterations
                    && back.reachable
                    && !back.must_assigned.is_subset(&state.must_assigned)
                {
                    let mut second_start = back.clone();
                    for target in &state.must_assigned {
                        second_start.record_assigned(target.clone());
                    }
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
                match iterations {
                    LoopIterations::Zero => unreachable!("handled above"),
                    LoopIterations::Once => after.merge_from(&back),
                    LoopIterations::Multiple {
                        may_skip,
                        may_exit_naturally,
                    } => {
                        if may_skip {
                            after.merge_from(state);
                        }
                        if may_exit_naturally {
                            after.merge_from(&back);
                        }
                    }
                }
                for broke in std::mem::take(&mut exits.breaks) {
                    after.merge_from(&broke);
                }
                exits.breaks = outer_breaks;
                exits.continues = outer_continues;
                *state = after;
            }
            Stmt::Fork { branches, .. } => {
                let base = state.clone();
                let mut newly_assigned: Vec<ConstWriteTarget> = Vec::new();
                let mut kept_temps = state.this_temps.clone();
                for branch in branches {
                    let mut branch_state = base.clone();
                    branch_state.reachable = true;
                    self.check_stmts(branch, &mut branch_state, exits)?;
                    let mut branch_new = Vec::new();
                    for target in &branch_state.must_assigned {
                        if !ConstFlowState::is_subsumed_in_must(&base.must_assigned, target) {
                            if newly_assigned
                                .iter()
                                .any(|existing| existing.conflicts_with(target))
                            {
                                let index = target.property_index();
                                let property = self
                                    .const_fields
                                    .values()
                                    .find(|&&(_, i)| i == index)
                                    .expect("const property index")
                                    .0;
                                return Err(AnalyzerError::ConstPropertyAssignment {
                                    owner: property.owner.clone(),
                                    name: property.name.clone(),
                                });
                            }
                            branch_new.push(target.clone());
                        }
                    }
                    newly_assigned.extend(branch_new);
                    kept_temps.retain(|name| branch_state.this_temps.contains(name));
                }
                state.invalidate_all_preds();
                for target in newly_assigned {
                    state.record_assigned(target);
                }
                state.this_temps = kept_temps;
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
                    let pred = PathPred::from_expr(left);
                    let mut right_state = state.clone();
                    if let Some(pred) = &pred {
                        right_state.assume(if *op == BinaryOp::LogicAnd {
                            pred.clone()
                        } else {
                            pred.negated()
                        });
                    }
                    self.check_expr(right, &mut right_state)?;
                    let skip_pred = pred.map(|p| {
                        if *op == BinaryOp::LogicAnd {
                            p
                        } else {
                            p.negated()
                        }
                    });
                    *state =
                        ConstFlowState::merge_conditional(&right_state, state, skip_pred.as_ref());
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
                let pred = PathPred::from_expr(condition);
                let mut then_state = state.clone();
                if let Some(pred) = &pred {
                    then_state.assume(pred.clone());
                }
                self.check_expr(then_expr, &mut then_state)?;
                let mut else_state = state.clone();
                if let Some(pred) = &pred {
                    else_state.assume(pred.negated());
                }
                self.check_expr(else_expr, &mut else_state)?;
                *state = ConstFlowState::merge_conditional(&then_state, &else_state, pred.as_ref());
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
                match callee {
                    Callee::Object(op) => match op.as_ref() {
                        system_functions::ObjectOp::Store(field) => {
                            self.record_write(
                                field,
                                args.first().and_then(Option::as_ref),
                                ConstWriteTarget::Whole,
                                state,
                            )?;
                            state.invalidate_object_state();
                        }
                        system_functions::ObjectOp::Container { op, .. } if op.mutates() => {
                            let set_index = (*op == system_functions::ContainerOp::Set)
                                .then(|| args.get(1).and_then(Option::as_ref))
                                .flatten();
                            if let Some(container) = args.first().and_then(Option::as_ref)
                                && let Some((field, receiver, const_indices)) =
                                    self.container_root(container, set_index)
                            {
                                self.record_write(
                                    field,
                                    receiver,
                                    |index| match const_indices {
                                        Some(indices) => ConstWriteTarget::Element(index, indices),
                                        None => ConstWriteTarget::Partial(index),
                                    },
                                    state,
                                )?;
                            }
                            state.invalidate_object_state();
                        }
                        _ => {}
                    },
                    Callee::Subroutine(_) => state.invalidate_all_preds(),
                    _ => {}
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{AnalyzerError, analyze_source};

    fn analyze_ctor(body: &str) -> Result<(), AnalyzerError> {
        let source = format!(
            r#"
module Top;
    localparam int ONE = 1;
    localparam int TWO = 2;
    class C;
        const int k;
        const int m[2];
        function new(bit flag = 0, bit flag2 = 0, C other = null);
            {body}
        endfunction
    endclass
    initial begin
        C c = new();
    end
endmodule
"#
        );
        analyze_source(&source, Path::new("const_ctor_loops.sv")).map(|_| ())
    }

    #[test]
    fn allows_single_iteration_and_zero_iteration_loops_for_const_properties() {
        for body in [
            "repeat (1) k = 7;",
            "repeat (ONE) k = 7;",
            "do k = 7; while (0);",
            "do begin k = 7; continue; end while (0);",
            "repeat (0) k = 1; k = 7;",
            "while (0) k = 1; k = 7;",
            "if (0) k = 1; k = 7;",
            "for (int i = 0; i < 1; i++) k = 7;",
            "for (int i = 0; i < 0; i++) k = 1; k = 7;",
            "if (flag) k = 1; if (!flag) k = 2;",
            "if (!flag) k = 1; if (flag) k = 2;",
            "if (flag == 1'b1) k = 1; if (flag != 1'b1) k = 2;",
            "if (flag) k = 1; if (flag2) k = 2;",
            "if (flag) k = 1; flag = 0; if (flag) k = 2;",
            "for (int i = 0; i < 2; i++) if (i == 0) k = 7;",
            "m[0] = 4; m[1] = 3;",
            "for (int i = 0; i < 2; i++) m[i] = i;",
            "if (flag) m[0] = 1; if (!flag) m[0] = 2; m[1] = 3;",
        ] {
            analyze_ctor(body).unwrap_or_else(|err| panic!("expected ok for `{body}`: {err}"));
        }
    }

    #[test]
    fn rejects_multi_iteration_and_follow_up_const_assignments() {
        for body in [
            "repeat (2) k = 7;",
            "repeat (TWO) k = 7;",
            "repeat (1) k = 7; k = 8;",
            "do k = 7; while (0); k = 8;",
            "do k = 7; while (1);",
            "for (int i = 0; i < 2; i++) k = 7;",
            "for (int i = 0; i < 1; i++) k = 7; k = 8;",
            "repeat (0) other.k = 7;",
            "if (flag) k = 1; if (flag) k = 2;",
            "if (flag) k = 1; if (!flag) k = 2; k = 3;",
            "if (flag) k = 1; else k = 2; k = 3;",
            "k = 1; if (flag) k = 2;",
            "m[0] = 4; m[0] = 5;",
            "m = '{1, 2}; m[0] = 4;",
            "m[0] = 4; m = '{1, 2};",
            "other.m[0] = 4;",
            "if (flag) m[0] = 1; else m = '{1, 2}; m[0] = 3;",
            "repeat (2) m[0] = 4;",
        ] {
            assert!(
                matches!(
                    analyze_ctor(body),
                    Err(AnalyzerError::ConstPropertyAssignment { .. })
                ),
                "expected ConstPropertyAssignment for `{body}`",
            );
        }
    }
}
