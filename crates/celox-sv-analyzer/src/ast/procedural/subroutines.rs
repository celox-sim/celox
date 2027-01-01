//! The functions and tasks of a scope: their arguments and the lowering of their bodies.
use super::*;

/// Run `epilogue` at each `return` in `body`. A returned value is first
/// stored in the result variable `result`, so the epilogue sees the effects
/// of evaluating it.
pub(in crate::ast) fn before_returns(
    body: &mut Vec<Stmt>,
    epilogue: &[Stmt],
    result: Option<&str>,
) {
    let mut pending = vec![body];
    while let Some(stmts) = pending.pop() {
        let mut index = 0;
        while index < stmts.len() {
            if let Stmt::Return(value) = &mut stmts[index] {
                let mut exit = Vec::new();
                if let (Some(value), Some(result)) = (value.take(), result) {
                    exit.push(Stmt::Assign {
                        lhs: LValue::Ident(result.to_owned()),
                        rhs: value,
                        nonblocking: false,
                    });
                    stmts[index] = Stmt::Return(Some(Expr::Ident(result.to_owned())));
                }
                exit.extend(epilogue.iter().cloned());
                let count = exit.len();
                stmts.splice(index..index, exit);
                index += count + 1;
                continue;
            }
            index += 1;
        }
        for stmt in stmts.iter_mut() {
            match stmt {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    pending.push(then_body);
                    pending.push(else_body);
                }
                Stmt::Case { items, default, .. } => {
                    pending.extend(items.iter_mut().map(|item| &mut item.body));
                    pending.extend(default.as_mut());
                }
                Stmt::Loop {
                    init, step, body, ..
                } => {
                    pending.push(init);
                    pending.push(step);
                    pending.push(body);
                }
                Stmt::Block { body, .. } => pending.push(body),
                // A `return` in a forked branch ends only that branch.
                _ => {}
            }
        }
    }
}

/// The declared arguments of a task or function: `(name, direction, type,
/// default)`. An argument without a direction takes the previous one's, and
/// one without a type the previous one's type (IEEE 1800-2023 13.3).
pub(in crate::ast) fn subroutine_param_declarations(
    native: &celox_sv_syntax::Subroutine,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: impl ToShared<i128, ConstEnv>,
    aliases: impl ToShared<Type, TypeAliases>,
) -> Converted<
    Vec<(
        String,
        ParamDirection,
        Type,
        Option<celox_sv_syntax::ExprId>,
    )>,
> {
    type_binding::subroutine_formals(
        native,
        tree,
        session,
        &PackedDimensions::new(HashMap::default(), env, aliases),
    )
}

/// The token that declares formal `source` of `native`, which keys its
/// name (see `BodyBuilder::declare_owned`); a formal a
/// prototype names without declaring is keyed by the subroutine.
fn formal_declaration(native: &celox_sv_syntax::Subroutine, source: &str) -> usize {
    native
        .ports
        .iter()
        .flatten()
        .chain(
            native
                .port_declarations
                .iter()
                .flat_map(|group| &group.ports),
        )
        .find(|port| {
            port.name
                .as_ref()
                .is_some_and(|name| instances::normalize_identifier(&name.spelling) == source)
        })
        .map_or(native.tokens.start, |port| port.tokens.start)
}

/// The return metadata of every function in the active generate items and
/// of the static functions of their classes, as its declaration gives it,
/// keyed by its (qualified) name: what an expression of a constant
/// function's body knows of a function it calls, such as the width a cast of
/// the result keeps (IEEE 1800-2023 6.24.1, 13.4.3), before discovery
/// publishes the scope's signatures. A function whose signature does not
/// bind has none here; it is rejected where its body is.
pub(in crate::ast) fn function_returns(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    type_aliases: &SharedAliases,
    const_env: &ConstEnv,
) -> Converted<HashMap<String, FunctionReturnMetadata>> {
    let mut returns = HashMap::default();
    for item in generate::subroutine_items(tree, session, const_env, type_aliases)?.iter() {
        let tree = &item.scoped(tree);
        let item_aliases = item.shared_type_aliases(type_aliases);
        for native_id in subroutine_owners::item(item.id, tree)? {
            let tree = &item.enter(tree);
            if let Some(metadata) =
                declared_return(native_id, tree, session, &item.env, &item_aliases)
            {
                let native = tree.declarations().subroutine(native_id);
                returns.insert(
                    item.name(&instances::normalize_identifier(&native.name.spelling)),
                    metadata,
                );
            }
        }
        for class in classes::item_classes(item.id, tree, session) {
            let tree = &item.enter(tree);
            let aliases = item.type_aliases(type_aliases);
            // A specialization's methods see its parameters (8.25).
            let (env, aliases) =
                classes::specializations::scope(session, &class, &item.env, &aliases);
            let (env, aliases): (SharedEnv, SharedAliases) = (env.into(), aliases.into());
            for (native_id, is_static) in classes::declared_methods(tree, session, &class)? {
                // Only a static method is called without a handle, as a
                // constant function may call one.
                if !is_static {
                    continue;
                }
                if let Some(metadata) = declared_return(native_id, tree, session, &env, &aliases) {
                    let native = tree.declarations().subroutine(native_id);
                    let name = classes::Class::subroutine_name(
                        &class,
                        &instances::normalize_identifier(&native.name.spelling),
                    );
                    returns.insert(item.name(&name), metadata);
                }
            }
        }
    }
    Ok(returns)
}

/// The return metadata of function `native_id` as its declaration gives
/// it, its formals and result bound with constants `env` and types
/// `aliases` of the scope that declares it; `None` for a task, or a function
/// whose signature does not bind.
fn declared_return(
    native_id: celox_sv_syntax::SubroutineId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &SharedEnv,
    aliases: &SharedAliases,
) -> Option<FunctionReturnMetadata> {
    let native = tree.declarations().subroutine(native_id);
    if native.kind != celox_sv_syntax::SubroutineKind::Function {
        return None;
    }
    let context = PackedDimensions::new(HashMap::default(), env, aliases);
    let params = type_binding::subroutine_formals(native, tree, session, &context).ok()?;
    let return_type = match native.return_type {
        Some(id)
            if matches!(
                tree.declarations().data_type(id).kind,
                celox_sv_syntax::DataTypeKind::Implicit
            ) =>
        {
            Some(type_binding::implicit_subroutine_type(id, tree, session, env, aliases).ok()?)
        }
        Some(id) => {
            type_binding::procedural_type(id, tree.declarations(), tree, session, env, aliases)
                .ok()?
        }
        None => None,
    };
    let return_type = return_type
        .map(|ty| unpacked_structs::record_array_storage(ty, tree, &session.types, &context))
        .transpose()
        .ok()?;
    let arguments = params
        .iter()
        .map(|(name, direction, _, default)| FunctionArgumentMetadata {
            name: name.clone(),
            direction: *direction,
            has_default: default.is_some(),
        })
        .collect();
    Some(FunctionReturnMetadata::from_type(
        tree,
        session,
        return_type.as_ref(),
        arguments,
        &context,
    ))
}

/// The argument names of every function and task in the active generate
/// items, in declaration order, keyed by their (qualified) names.
pub(in crate::ast) fn subroutine_argument_names(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &SharedAliases,
) -> Result<
    (
        HashMap<String, Vec<String>>,
        HashMap<String, Vec<VariableDimensions>>,
        lifetimes::Directions,
    ),
    AnalyzerError,
> {
    let mut names = HashMap::default();
    let mut shapes = HashMap::default();
    let mut directions = HashMap::default();
    for item in generate::subroutine_items(tree, session, const_env, type_aliases)?.iter() {
        let tree = &item.scoped(tree);
        let item_aliases = item.shared_type_aliases(type_aliases);
        for native_id in subroutine_owners::item(item.id, tree)? {
            let native = tree.declarations().subroutine(native_id);
            let tree = &item.enter(tree);
            let context = PackedDimensions::new(HashMap::default(), &item.env, &item_aliases);
            let params = type_binding::subroutine_formals(native, tree, session, &context)?;
            let qualified = item.name(&instances::normalize_identifier(&native.name.spelling));
            let mut param_shapes: Vec<VariableDimensions> = params
                .iter()
                .map(|(_, _, r#type, _)| {
                    bound_dimensions_from_type(
                        &scoped_type(r#type.clone(), &item.env),
                        &tree.functions,
                        &mut session.types,
                        &item.env,
                    )
                })
                .collect();
            if let Some(ports) = &native.ports {
                for (port, shape) in ports.iter().zip(&mut param_shapes) {
                    shape.dpi.open = dpi::OpenArray::forwarded(port, tree, session, &context)?
                        .map(|(open, _)| open);
                    shape.dpi.sized =
                        dpi::marked(port, tree.declarations(), "celox_dpi_sized_array");
                    shape.dpi.scalar_output =
                        dpi::marked(port, tree.declarations(), "celox_dpi_scalar_output");
                    shape.dpi.caller = dpi::marked(port, tree.declarations(), "celox_dpi_caller");
                }
            }
            let param_directions: Vec<ParamDirection> =
                params.iter().map(|(_, direction, ..)| *direction).collect();
            directions.insert(qualified.clone(), param_directions);
            let params: Vec<String> = params.into_iter().map(|(name, ..)| name).collect();
            names.insert(qualified.clone(), params);
            shapes.insert(qualified, param_shapes);
        }
        // A covergroup the item declares is a type of the scope (IEEE
        // 1800-2023 19.3), whose header binds here, where it is declared.
        if let celox_sv_syntax::BodyItemKind::Covergroup(id) =
            tree.declarations().body_item(item.id).kind
            && crate::ast::covergroups::place(tree, id) == crate::ast::covergroups::Place::Scope
        {
            let tree = &item.enter(tree);
            let context = PackedDimensions::new(HashMap::default(), &item.env, &item_aliases);
            let model = crate::ast::covergroups::declare(
                tree,
                session,
                id,
                Some(item.scope_name()),
                &context,
            )?;
            if model.rejection.is_none() {
                let handle = classes::handle(&mut session.types, &model.name);
                for (name, formals) in crate::ast::covergroups::signatures(&model, &handle, &handle)
                {
                    directions.insert(
                        name.clone(),
                        formals.iter().map(|(_, direction, _)| *direction).collect(),
                    );
                    shapes.insert(
                        name.clone(),
                        formals
                            .iter()
                            .map(|(_, _, r#type)| {
                                bound_dimensions_from_type(
                                    &scoped_type(r#type.clone(), &item.env),
                                    &tree.functions,
                                    &mut session.types,
                                    &item.env,
                                )
                            })
                            .collect(),
                    );
                    names.insert(name, formals.into_iter().map(|(name, ..)| name).collect());
                }
            }
        }
        for class in classes::item_classes(item.id, tree, session) {
            class_argument_names(
                tree,
                session,
                item,
                &class,
                type_aliases,
                (&mut names, &mut shapes, &mut directions),
            )?;
        }
    }
    Ok((names, shapes, directions))
}

/// The argument names, shapes and directions of the methods of `class`,
/// declared in body item `item`, into `out`: its declared methods and
/// dispatchers, the subroutines of its embedded covergroups, its
/// randomization methods, its constructor and its `$cast` helper.
fn class_argument_names(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    item: &generate::Item,
    class: &str,
    type_aliases: &SharedAliases,
    (names, shapes, directions): (
        &mut HashMap<String, Vec<String>>,
        &mut HashMap<String, Vec<VariableDimensions>>,
        &mut lifetimes::Directions,
    ),
) -> Converted<()> {
    let class = class.to_owned();
    let tree = &item.enter(tree);
    let aliases = item.type_aliases(type_aliases);
    // A specialization's methods see its parameters (8.25).
    let (env, aliases) = classes::specializations::scope(session, &class, &item.env, &aliases);
    let handle = classes::handle_type(tree, session, &class)
        .ok_or_else(|| unsupported(format!("class `{class}`")))?;
    let mut constructor = false;
    let this = (
        classes::THIS.to_owned(),
        ParamDirection::Input,
        handle.clone(),
        None,
    );
    let mut methods = classes::declared_methods(tree, session, &class)?
        .into_iter()
        .map(|(native_id, is_static)| {
            let name = instances::normalize_identifier(
                &tree.declarations().subroutine(native_id).name.spelling,
            );
            (
                classes::Class::subroutine_name(&class, &name),
                native_id,
                is_static,
            )
        })
        .collect::<Vec<_>>();
    // A class that cannot be laid out reports why where it is
    // lowered.
    let layout = classes::class(tree, session, &class, &env, &aliases).ok();
    if let Some(layout) = &layout {
        methods.extend(layout.dispatched_methods().map(|method| {
            (
                classes::Class::dispatcher_name(&class, &method.name),
                method.native,
                false,
            )
        }));
    }
    // The methods bind their formals in one context of the class.
    let context = PackedDimensions::new(HashMap::default(), &env, &aliases);
    for (name, native_id, is_static) in methods {
        let native = tree.declarations().subroutine(native_id);
        let mut params = type_binding::subroutine_formals(native, tree, session, &context)?;
        constructor |= native.kind == celox_sv_syntax::SubroutineKind::Constructor;
        if !is_static {
            params.insert(0, this.clone());
        }
        let qualified = item.name(&name);
        directions.insert(
            qualified.clone(),
            params.iter().map(|(_, direction, ..)| *direction).collect(),
        );
        shapes.insert(
            qualified.clone(),
            params
                .iter()
                .map(|(_, _, r#type, _)| {
                    bound_dimensions_from_type(
                        &scoped_type(r#type.clone(), &env),
                        &tree.functions,
                        &mut session.types,
                        &env,
                    )
                })
                .collect(),
        );
        names.insert(
            qualified,
            params.into_iter().map(|(name, ..)| name).collect(),
        );
    }
    // The subroutines of the covergroups embedded in the class (IEEE
    // 1800-2023 19.4) take its object first.
    for model in layout
        .iter()
        .flat_map(|layout| &layout.covergroups)
        .filter(|model| model.owner.as_deref() == Some(class.as_str()) && model.rejection.is_none())
    {
        let own = classes::handle(&mut session.types, &model.name);
        for (name, formals) in crate::ast::covergroups::signatures(model, &handle, &own) {
            directions.insert(
                name.clone(),
                formals.iter().map(|(_, direction, _)| *direction).collect(),
            );
            shapes.insert(
                name.clone(),
                formals
                    .iter()
                    .map(|(_, _, r#type)| {
                        bound_dimensions_from_type(
                            &scoped_type(r#type.clone(), &env),
                            &tree.functions,
                            &mut session.types,
                            &env,
                        )
                    })
                    .collect(),
            );
            names.insert(name, formals.into_iter().map(|(name, ..)| name).collect());
        }
    }
    for method in super::randomization::builtin_methods(
        layout.as_ref().is_some_and(|class| class.base.is_none()),
        |hook| {
            layout
                .as_ref()
                .is_some_and(|class| class.method(hook).is_some())
        },
    ) {
        let qualified = item.name(&classes::Class::subroutine_name(&class, method));
        let mut param_names = vec![classes::THIS.to_owned()];
        let mut param_shapes = vec![bound_dimensions_from_type(
            &handle,
            &tree.functions,
            &mut session.types,
            &env,
        )];
        if let Some((argument, ty)) =
            super::randomization::randomization_method_argument(method, || {
                layout.as_ref().map_or_else(
                    || classes::unsigned_type(1),
                    |layout| layout.selection_type(),
                )
            })
        {
            param_names.push(argument.into());
            param_shapes.push(bound_dimensions_from_type(
                &ty,
                &tree.functions,
                &mut session.types,
                &env,
            ));
        }
        directions.insert(
            qualified.clone(),
            vec![ParamDirection::Input; param_names.len()],
        );
        shapes.insert(qualified.clone(), param_shapes);
        names.insert(qualified, param_names);
    }
    let handle = bound_dimensions_from_type(
        &scoped_type(handle, &env),
        &tree.functions,
        &mut session.types,
        &env,
    );
    if !constructor && !layout.is_some_and(|layout| layout.is_interface) {
        let qualified = item.name(&classes::Class::subroutine_name(&class, "new"));
        directions.insert(qualified.clone(), vec![ParamDirection::Input]);
        shapes.insert(qualified.clone(), vec![handle.clone()]);
        names.insert(qualified, vec![classes::THIS.to_owned()]);
    }
    let qualified = item.name(&classes::Class::cast_name(&class));
    directions.insert(
        qualified.clone(),
        vec![ParamDirection::Inout, ParamDirection::Input],
    );
    shapes.insert(qualified.clone(), vec![handle.clone(), handle]);
    names.insert(
        qualified,
        vec![CAST_DESTINATION.to_owned(), CAST_SOURCE.to_owned()],
    );
    Ok(())
}

/// [`subroutine_argument_names`] of the methods of `specializations` only,
/// classes that the scope of `tree` declares the templates of.
pub(in crate::ast) fn specialization_argument_names(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    specializations: &HashMap<String, std::sync::Arc<classes::specializations::Specialization>>,
) -> Result<
    (
        HashMap<String, Vec<String>>,
        HashMap<String, Vec<VariableDimensions>>,
        lifetimes::Directions,
    ),
    AnalyzerError,
> {
    let mut names = HashMap::default();
    let mut shapes = HashMap::default();
    let mut directions = HashMap::default();
    let const_env = ConstEnv::default();
    let type_aliases = SharedAliases::default();
    for item in generate::subroutine_items(tree, session, &const_env, &type_aliases)?.iter() {
        let tree = &item.scoped(tree);
        for class in classes::item_classes(item.id, tree, session) {
            if let Some(parent) = specializations.get(&class) {
                let caller = session.discovering_specialization.replace(parent.clone());
                let result = class_argument_names(
                    tree,
                    session,
                    item,
                    &class,
                    &type_aliases,
                    (&mut names, &mut shapes, &mut directions),
                );
                session.discovering_specialization = caller;
                result?;
            }
        }
    }
    Ok((names, shapes, directions))
}

/// Every function and task of the active generate items, with statement
/// bodies.
pub(in crate::ast) fn subroutines_from_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
) -> Result<Vec<Subroutine>, AnalyzerError> {
    subroutines_from_scope_with(
        tree,
        session,
        const_env,
        packed_dimensions,
        parameter_literals,
        state,
        None,
    )
}

/// The subroutines of a module. With `rejected`, a subroutine that cannot be
/// lowered is left out and the reason recorded under its name, instead of
/// failing.
pub(in crate::ast) fn subroutines_from_scope_with(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    rejected: Option<&mut HashMap<String, AnalyzerError>>,
) -> Result<Vec<Subroutine>, AnalyzerError> {
    subroutines_with_symbolic_parameters(
        tree,
        session,
        const_env,
        packed_dimensions,
        parameter_literals,
        state,
        rejected,
        &HashSet::default(),
        ClassMethods::All,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ast) fn subroutines_with_symbolic_parameters(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    rejected: Option<&mut HashMap<String, AnalyzerError>>,
    symbolic_parameters: &HashSet<String>,
    class_methods: ClassMethods,
) -> Result<Vec<Subroutine>, AnalyzerError> {
    subroutines_of_classes(
        tree,
        session,
        const_env,
        packed_dimensions,
        parameter_literals,
        state,
        rejected,
        symbolic_parameters,
        class_methods,
        None,
    )
}

/// [`subroutines_with_symbolic_parameters`], with `only_classes` the methods
/// of those classes alone: the subroutines of the scope are left out, and
/// nothing is taken over from or recorded for the last analysis of the
/// package (see `classes::foreign::specialize`).
#[allow(clippy::too_many_arguments)]
pub(in crate::ast) fn subroutines_of_classes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    mut rejected: Option<&mut HashMap<String, AnalyzerError>>,
    symbolic_parameters: &HashSet<String>,
    class_methods: ClassMethods,
    only_classes: Option<&HashSet<String>>,
) -> Result<Vec<Subroutine>, AnalyzerError> {
    let module_type_aliases = &packed_dimensions.type_aliases;
    let mut subroutines: Vec<Subroutine> = Vec::new();
    // The names of `subroutines`.
    let mut names = HashSet::default();
    let active = generate::subroutine_items(tree, session, const_env, module_type_aliases)?;
    let mut views = generate::ScopeViews::with_literals(packed_dimensions, parameter_literals);
    // What the last analysis of the package lowered for its classes, and
    // what this pass lowers for the next.
    let package = reused_package(tree, session, state, symbolic_parameters, class_methods)
        .filter(|_| only_classes.is_none());
    let mut lowered = Lowered::default();
    let mut previous = None;
    if package.is_some() {
        lowered.known = classes::visible_classes(tree, session)
            .into_iter()
            .collect();
    }
    if let Some(last) = package
        .as_deref()
        .and_then(|package| session.foreign.lowered(package))
        && let Some(outdated) = outdated_classes(
            tree,
            session,
            const_env,
            module_type_aliases,
            &last,
            &lowered.known,
        )
    {
        previous = Some((last, outdated));
    }
    for item in active.iter() {
        let tree = &item.scoped(tree);
        if item.is_parameter_declaration(tree.declarations()) {
            continue;
        }
        let mut owners = if only_classes.is_some() {
            Vec::new()
        } else {
            subroutine_owners::item(item.id, tree)?
        };
        // A subroutine whose statics the file names is lowered before the
        // others, which may name them (see `static_references`).
        owners.sort_by_key(|&id| {
            let name =
                instances::normalize_identifier(&tree.declarations().subroutine(id).name.spelling);
            !static_references::named(tree, &name)
        });
        for native_id in owners {
            // A function that no constant expression calls is not lowered
            // for constant evaluation (see `const_functions::constant_call_names`).
            if session.constant_calls_only
                && session.foreign.constant_calls_report().is_none()
                && let Some(names) = session.foreign.constant_calls()
                && !names.contains(&instances::normalize_identifier(
                    &tree.declarations().subroutine(native_id).name.spelling,
                ))
            {
                continue;
            }
            let (item_dimensions, literals) = views.get(item);
            let item_dimensions = if symbolic_parameters.is_empty() {
                std::borrow::Cow::Borrowed(item_dimensions)
            } else {
                let mut dimensions = item_dimensions.clone();
                for parameter in symbolic_parameters {
                    dimensions.const_env.remove(parameter);
                    dimensions.parameter_values.remove(parameter);
                }
                std::borrow::Cow::Owned(dimensions)
            };
            let item_dimensions = &*item_dimensions;

            let declaration_env: SharedEnv = if symbolic_parameters.is_empty() {
                item.env.clone()
            } else {
                item.env
                    .iter()
                    .filter(|(name, _)| !symbolic_parameters.contains(*name))
                    .map(|(name, value)| (name.clone(), *value))
                    .collect()
            };

            let tree = &item.enter(tree);
            let type_aliases = item.shared_type_aliases(module_type_aliases);
            let name = instances::normalize_identifier(
                &tree.declarations().subroutine(native_id).name.spelling,
            );
            let lowered = lower_subroutine(
                native_id,
                tree,
                session,
                &declaration_env,
                &type_aliases,
                item_dimensions,
                literals,
                state,
                item,
                None,
                None,
                None,
            );
            let mut subroutine = match (lowered, rejected.as_deref_mut()) {
                (Ok(subroutine), _) => subroutine,
                (Err(error), Some(rejected)) => {
                    rejected.insert(name, error);
                    continue;
                }
                (Err(error), None) => return Err(error),
            };
            dpi::connect_receivers(
                tree,
                item_dimensions,
                tree.declarations().subroutine(native_id),
                &mut subroutine,
            );
            if !names.insert(subroutine.name.clone()) {
                return Err(unsupported(format!(
                    "duplicate function declaration `{}`",
                    subroutine.name
                )));
            }
            subroutines.push(subroutine);
        }
        if class_methods == ClassMethods::None {
            continue;
        }
        for class in classes::item_classes(item.id, tree, session) {
            if only_classes.is_some_and(|only| !only.contains(&class)) {
                continue;
            }
            if session.constant_calls_only
                && session.foreign.constant_calls_report().is_none()
                && let Some(names) = session.foreign.constant_calls()
                && !classes::declared_methods(tree, session, &class).is_ok_and(|methods| {
                    methods.iter().any(|&(id, _)| {
                        names.contains(&instances::normalize_identifier(
                            &tree.declarations().subroutine(id).name.spelling,
                        ))
                    })
                })
            {
                continue;
            }
            let taken = previous
                .as_ref()
                .filter(|(_, outdated)| !outdated.contains(&class))
                .and_then(|(last, _)| last.classes.get(&class))
                .cloned();
            let methods = if let Some(taken) = taken {
                taken.replay(session, state);
                let methods = taken.methods.clone();
                lowered.classes.insert(class.clone(), taken);
                methods
            } else {
                #[cfg(test)]
                if class_methods == ClassMethods::All {
                    CLASS_LOWERINGS.with(|count| count.set(count.get() + 1));
                }
                let mark = package.as_ref().map(|_| Mark::of(session, state));
                let (item_dimensions, literals) = views.get(item);
                let tree = &item.enter(tree);
                let type_aliases = item.type_aliases(module_type_aliases);
                let methods = lower_class(
                    &class,
                    tree,
                    session,
                    &item.env,
                    &type_aliases,
                    item_dimensions,
                    literals,
                    state,
                    item,
                    class_methods,
                );
                if let Some(mark) = mark {
                    lowered.classes.insert(
                        class.clone(),
                        std::sync::Arc::new(LoweredClass::since(
                            mark,
                            methods.clone(),
                            session,
                            state,
                        )),
                    );
                }
                methods
            };
            match (methods, rejected.as_deref_mut()) {
                (Ok(methods), _) => {
                    names.extend(methods.iter().map(|method| method.name.clone()));
                    subroutines.extend(methods);
                }
                (Err(error), Some(rejected)) => {
                    rejected.insert(class, error);
                }
                (Err(error), None) => return Err(error),
            }
        }
    }
    if let Some(package) = package {
        lowered.counter = *state.counter;
        session.foreign.record_lowered(package, lowered);
    }
    Ok(subroutines)
}

/// The class identifiers that the case on the class of an object in `body`,
/// the body of a dispatcher or a `$cast` helper, selects.
/// The IR type of formal or result `ty` of a subroutine: the constants of
/// `declaration_env`, those of the scope that declares it, its class's
/// parameters among them, become their values, and the type is bound in
/// `item`'s, where the subroutine is lowered (IEEE 1800-2023 6.18, 13.3).
fn interface_type(
    session: &mut Session,
    tree: &AnalysisContext<'_>,
    ty: Type,
    declaration_env: &ConstEnv,
    item: &generate::Item,
) -> crate::ir::Type {
    let mut ty = scoped_type(ty, declaration_env);
    semantic_types::bind_declared(&mut session.types, &tree.functions, &mut ty, &item.env);
    super::super::ir_type(session, &tree.functions, ty, &item.env)
}

pub(in crate::ast) fn case_ids(body: &[Stmt]) -> HashSet<u32> {
    let Some(Stmt::Case { items, .. }) = body.first() else {
        return HashSet::default();
    };
    items
        .iter()
        .flat_map(|item| &item.labels)
        .filter_map(|label| match label {
            CaseLabel::Value(Expr::Literal(literal)) => literal.strip_prefix("32'd")?.parse().ok(),
            _ => None,
        })
        .collect()
}

/// Shared native subroutine lowering for execution and expression-form plans.
/// Native ownership/control is identical in both consumers; typed headers remain
/// borrowed operands until their independent type kernels are migrated.
#[allow(clippy::too_many_arguments)]
pub(in crate::ast) fn lower_subroutine(
    native_id: celox_sv_syntax::SubroutineId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration_env: &SharedEnv,
    type_aliases: &SharedAliases,
    item_dimensions: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    item: &generate::Item,
    class: Option<&classes::Class>,
    dispatch: Option<&[(String, Vec<u32>)]>,
    class_scope: Option<&ClassScope>,
) -> Converted<Subroutine> {
    let native = tree.declarations().subroutine(native_id);
    let name = instances::normalize_identifier(&native.name.spelling);
    let constructor = native.kind == celox_sv_syntax::SubroutineKind::Constructor;
    let is_static = dispatch.is_none()
        && class.is_some_and(|class| {
            class
                .methods
                .iter()
                // An inherited method of a class of another source may
                // have the same identifier.
                .any(|method| {
                    method.native == native_id
                        && method.owner == class.name
                        && method.qualifiers.is_static
                })
        });
    let handle = class
        .map(|class| {
            classes::handle_type(tree, session, &class.name)
                .ok_or_else(|| unsupported(format!("class `{}`", class.name)))
        })
        .transpose()?;
    let params =
        subroutine_param_declarations(native, tree, session, declaration_env, type_aliases)?;
    let mut formal_names = HashSet::default();
    if let Some((name, ..)) = params
        .iter()
        .find(|(name, ..)| !formal_names.insert(name.as_str()))
    {
        return Err(unsupported(format!("duplicate function argument `{name}`")));
    }
    let return_type = match native.return_type {
        _ if constructor => handle.clone(),
        Some(id)
            if matches!(
                tree.declarations().data_type(id).kind,
                celox_sv_syntax::DataTypeKind::Implicit
            ) =>
        {
            Some(type_binding::implicit_subroutine_type(
                id,
                tree,
                session,
                declaration_env,
                type_aliases,
            )?)
        }
        Some(id) => type_binding::procedural_type(
            id,
            tree.declarations(),
            tree,
            session,
            declaration_env,
            type_aliases,
        )?,
        None => None,
    };
    let return_type = return_type
        .map(|ty| {
            let context = PackedDimensions::new(HashMap::default(), declaration_env, type_aliases);
            unpacked_structs::record_array_storage(ty, tree, &session.types, &context)
        })
        .transpose()?;
    if return_type
        .as_ref()
        .into_iter()
        .chain(params.iter().map(|(_, _, ty, _)| ty))
        .filter(|ty| !ty.unpacked_ranges.is_empty())
        .filter_map(|ty| ty.unpacked_struct_in(&session.types))
        .any(|aggregate| aggregate.leaves().iter().any(|leaf| leaf.default.is_some()))
    {
        return Err(unsupported(
            "unpacked structure member initial values in subroutine interfaces",
        ));
    }
    if return_type
        .as_ref()
        .and_then(|ty| ty.unpacked_struct_in(&session.types))
        .is_some_and(|aggregate| aggregate.has_array_members())
    {
        return Err(unsupported(
            "unpacked structure array members in subroutine interfaces",
        ));
    }
    if class.is_some()
        && return_type
            .as_ref()
            .into_iter()
            .chain(params.iter().map(|(_, _, ty, _)| ty))
            .any(|ty| ty.is_unpacked_union())
    {
        return Err(unsupported(
            "unpacked union in the interface of a class method",
        ));
    }
    // An event control could not tell a call of such a function from a
    // value (IEEE 1800-2023 15.5).
    if return_type
        .as_ref()
        .is_some_and(|ty| ty.kind() == TypeKind::Event)
    {
        return Err(unsupported("function returning an event"));
    }
    let qualified_name = item.name(&match class {
        Some(class) if dispatch.is_some() => classes::Class::dispatcher_name(&class.name, &name),
        Some(class) => classes::Class::subroutine_name(&class.name, &name),
        None => name.clone(),
    });
    let scope = scope_name(tree, session, declaration_env, native.tokens, class, &name);
    // The scope of the class is entered already when no static variable of
    // a subroutine is bound in it, which is what each method would bind.
    let class_scope = class_scope.filter(|_| {
        class.is_some_and(|class| super::static_references::bind_none(tree, state, class))
    });
    let mut builder = match class_scope {
        Some(class_scope) => BodyBuilder::in_class_scope(
            tree,
            session,
            class_scope,
            state,
            system_functions::Body::Subroutine,
        ),
        None => BodyBuilder::new(
            tree,
            session,
            item_dimensions,
            state,
            system_functions::Body::Subroutine,
        ),
    };
    builder.set_owner(qualified_name.clone());
    // A subroutine of a generate block is named under it.
    let scope = match (builder.dims.scope_name.as_deref(), scope) {
        (
            Some(expression_binding::ScopeName::Relative(block)),
            expression_binding::ScopeName::Relative(path),
        ) => expression_binding::ScopeName::Relative(format!("{block}.{path}")),
        (_, scope) => scope,
    };
    builder.dims.scope_name = Some(std::sync::Arc::new(scope));
    builder.task_timing = native.kind == celox_sv_syntax::SubroutineKind::Task;
    let first_local = builder.state.locals.len();
    builder.automatic = match native.lifetime.as_deref() {
        Some("automatic") => true,
        Some("static") => false,
        Some(_) => {
            return Err(AnalyzerError::Parse(
                "unknown native subroutine lifetime".into(),
            ));
        }
        // Methods are automatic (IEEE 1800-2023 8.6).
        None => builder.automatic || class.is_some(),
    };
    if !builder.automatic
        && let Some((argument, ..)) = params
            .iter()
            .find(|(_, direction, ..)| direction.is_reference())
    {
        return Err(AnalyzerError::InvalidRefArgument {
            subroutine: name.clone(),
            argument: argument.clone(),
            detail: "a subroutine with a static lifetime cannot pass arguments by reference \
                     (IEEE 1800-2023 13.5.2)"
                .into(),
        });
    }
    let first_static = builder.state.statics.len();
    if class_scope.is_none() {
        builder.push_scope();
    }
    if let Some(class) = class {
        if class_scope.is_none() {
            builder.enter_class_scope(class);
        }
        builder.dims.constructor = constructor;
        builder.dims.method_name = Some(name.clone());
        // Method formals and locals may shadow properties, but not another
        // declaration in the method's own lexical scope (8.5, 6.21).
        builder.push_scope();
    }
    // A method that is not static receives the handle of its object first,
    // and a constructor returns the handle of the object it initializes.
    // Its defaults are evaluated in the scope of the method, so they may
    // use the object (IEEE 1800-2023 13.5.3); the frontend replaces the
    // handle with the receiver of a call that uses one.
    let this = handle.clone().filter(|_| !is_static).map(|handle| {
        (
            classes::THIS.to_owned(),
            ParamDirection::Input,
            handle,
            None,
        )
    });
    let mut this_name = this.as_ref().map(|(source, _, r#type, _)| {
        builder.declare_owned(source, r#type.clone(), native.tokens.start)
    });
    // An inline enumeration on a DPI formal introduces its members
    // before the defaults, even when the adapter needs a shared typedef.
    let mut ports = native
        .ports
        .iter()
        .flatten()
        .map(|p| (p.tokens, p.data_type))
        .chain(native.port_declarations.iter().flat_map(|group| {
            group
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| (if i == 0 { group.tokens } else { p.tokens }, p.data_type))
        }));
    // Defaults bind in the enclosing declaration scope, before
    // any formal can shadow those names (IEEE 1800-2023 13.5.3).
    let defaults = params
        .iter()
        .map(|(formal, direction, ty, default)| {
            if let Some((range, id)) = ports.next()
                && let Some(id) = dpi::formal_enum(tree.declarations(), range, id)
            {
                builder.bind_enum_members(id, ty)?;
            }
            default
                .map(|root| {
                    // A default of an unpacked array formal is assigned to
                    // it like an actual (IEEE 1800-2023 7.6, 13.5.3).
                    if !ty.unpacked_ranges.is_empty() {
                        array_compatibility::check_native_unpacked_assignment(
                            tree,
                            builder.session,
                            root,
                            &dimensions_from_type(ty),
                            || format!("default of `{formal}`"),
                            &builder.dims,
                        )?;
                    }
                    expression_binding::check_chandle_assignment(
                        ty.is_chandle() && ty.unpacked_ranges.is_empty(),
                        root,
                        tree,
                        tree.declarations(),
                        &builder.dims,
                        builder.session,
                    )?;
                    // That of a class handle formal, a handle its class
                    // takes (8.16).
                    if let Some(class) = ty
                        .class_in(&builder.session.types)
                        .filter(|_| ty.unpacked_ranges.is_empty())
                    {
                        expression_binding::check_handle_assignment(
                            tree,
                            builder.session,
                            root,
                            tree.declarations(),
                            &builder.dims,
                            &class,
                            || format!("default of `{formal}`"),
                        )?;
                    }
                    // Bind a default to its formal just as an explicit argument
                    // is bound, including the nominal type of a whole union.
                    let shape = (!ty.unpacked_ranges.is_empty()
                        || ty.tagged_identity().is_some()
                        || ty.is_unpacked_union()
                        || ty.is_unpacked_struct_in(&builder.session.types)
                        || ty.is_chandle() && ty.unpacked_ranges.is_empty()
                        || ty.container().is_some() && *direction == ParamDirection::Input)
                        .then(|| dimensions_from_type(ty));
                    let mut value = expression_binding::bind_value(
                        root,
                        tree.declarations(),
                        tree,
                        builder.session,
                        &builder.dims,
                        shape.as_ref(),
                    )?;
                    builder.names.rename_expr(&mut value);
                    Ok(value)
                })
                .transpose()
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The body of a free subroutine of a package or of a compilation unit
    // reads only names declared in it, its scope or what that imports
    // (IEEE 1800-2023 6.6, 23.9), analyzed whether or not anything calls it.
    // Its defaults, bound above, are left to the calls that use them
    // (13.5.3).
    builder.dims.declared_values = tree.declared_values && class.is_none();
    let mut lowered_params = Vec::new();
    let mut formal_types = HashMap::default();
    let defaults = this
        .iter()
        .map(|_| None)
        .chain(defaults)
        .collect::<Vec<_>>();
    let mut aggregate_formals = Vec::new();
    // Isolate constructor formals and constructor-local declarations in an
    // inner scope so class property declaration initializers bind in class
    // scope + `this` without being shadowed by `new()`'s formals or locals
    // (IEEE 1800-2023 8.7, 8.17, 23.9).
    let constructor_formal_scope = constructor && class.is_some();
    if constructor_formal_scope {
        builder.push_scope();
    }
    for ((source, direction, r#type, _), default) in this.into_iter().chain(params).zip(defaults) {
        let name = match this_name.take() {
            Some(name) => name,
            // Named by the subroutine and their declarations, so that every
            // analysis lowering the subroutine names the same ones: those of
            // a static subroutine are static variables (IEEE 1800-2023
            // 13.3.1), and a scope may lower the methods of another's
            // classes, with their formals.
            None => {
                let declaration = formal_declaration(native, &source);
                let unique = builder.declare_owned(&source, r#type.clone(), declaration);
                // A formal of a static subroutine is a static variable of
                // it (IEEE 1800-2023 13.3.1).
                if !builder.automatic {
                    builder.register_static(&source, &unique, r#type.clone());
                }
                unique
            }
        };
        let mut forwarded = false;
        if direction.is_reference() {
            builder.reference_formals.insert(name.clone());
            // Inside an adapter the open-array reference carries only its
            // element type. Keep the rank for calls to the helper imports.
            if let Some(shape) = builder
                .dims
                .subroutine_param_shapes
                .get(&qualified_name)
                .and_then(|params| params.get(lowered_params.len()))
                .filter(|shape| shape.dpi.open.is_some())
                .cloned()
            {
                builder.dims.insert(source.clone(), shape);
                forwarded = true;
            }
        }
        // The reference names the whole array. Splitting its element
        // into scalar members here would lose the actual's dimensions.
        if !forwarded
            && r#type.unpacked_ranges.is_empty()
            && r#type.is_unpacked_struct_in(&builder.session.types)
        {
            aggregate_formals.push((lowered_params.len(), r#type.clone()));
        }
        formal_types.insert(name.clone(), scoped_type(r#type.clone(), declaration_env));
        let dpi_shape = builder
            .dims
            .subroutine_param_shapes
            .get(&qualified_name)
            .and_then(|params| params.get(lowered_params.len()));
        lowered_params.push(SubroutineParam {
            name,
            source_name: source,
            direction,
            r#type: interface_type(builder.session, tree, r#type, declaration_env, item)
                .with_dpi_formal(dpi_shape.map(|shape| shape.dpi).unwrap_or_default()),
            default,
            leaves: Vec::new(),
        });
    }
    // So is the result of a function, and `this`, declared with the
    // function.
    let return_var = return_type
        .as_ref()
        .map(|r#type| builder.declare_owned(&name, r#type.clone(), native.tokens.start));
    if let (Some(name), Some(ty)) = (&return_var, &return_type) {
        formal_types.insert(name.clone(), scoped_type(ty.clone(), declaration_env));
    }
    // A return statement's value is received by the result as an assignment
    // to it receives its value (IEEE 1800-2023 13.4.1): the declared result
    // type is the target its patterns and other contextual operands take
    // their shape from (10.9).
    builder.return_shape = return_type.as_ref().map(dimensions_from_type);
    // An argument of unpacked structure type is passed as its flat value;
    // the body works on its members (see `unpacked_structs`).
    let mut aggregate_prologue = Vec::new();
    // An inout actual can be dynamically sized. Copy-in must check its
    // current length before the body reads or writes the fixed formal (7.6).
    // A DPI adapter can forward a flat field directly. Leave the
    // length check to the helper that copies the actual to C, which
    // knows whether it has a heap handle (7.7, 35.6.1).
    for param in lowered_params
        .iter()
        .filter(|p| p.direction == ParamDirection::Inout && !p.r#type.is_dpi_sized_formal())
    {
        if let Some(storage) = formal_types[&param.name].container()
            && let Some(size) = storage.fixed_size()
        {
            aggregate_prologue.push(containers::guard_fixed_size(
                Expr::Ident(param.name.clone()),
                &storage.layout,
                size,
                Vec::new(),
                vec![Stmt::Return(return_var.clone().map(Expr::Ident))],
            ));
        }
    }
    // Output formals and results start with an allocated fixed array, once
    // per activation for automatic subroutines and once per scope for statics.
    // A sized DPI output uses a separate, default-initialized buffer.
    // Do not write its forwarded destination before the call returns.
    let mut static_defaults = Vec::new();
    for name in lowered_params
        .iter()
        .filter(|p| p.direction == ParamDirection::Output && !p.r#type.is_dpi_sized_formal())
        .map(|p| &p.name)
        .chain(return_var.iter())
    {
        if let Some(storage) = formal_types[name].container().filter(|s| s.fixed.is_some()) {
            let init = Stmt::Assign {
                lhs: LValue::Ident(name.clone()),
                rhs: containers::fixed_default(storage),
                nonblocking: false,
            };
            if builder.automatic {
                aggregate_prologue.push(init);
            } else {
                static_defaults.push((name.clone(), init));
            }
        }
    }
    // A structure output or function result starts with its member
    // defaults (IEEE 1800-2023 7.2.2). An automatic call gets fresh
    // members. Static members keep their values across calls (6.21).
    // Each constant function call has its own initial values, including
    // calls of static functions (13.4.3). Its body runs at elaboration,
    // before the simulation-time static initializers.
    let initialize_on_entry = builder.automatic || builder.state.constant_evaluation;
    let mut initialize_members =
        |record: &unpacked_structs::UnpackedStruct, names: &[String], prologue: &mut Vec<Stmt>| {
            for (name, leaf) in names.iter().zip(record.leaves()) {
                if initialize_on_entry {
                    prologue.push(Stmt::Local {
                        name: name.clone(),
                        init: leaf.default,
                    });
                } else if let Some(rhs) = leaf.default {
                    formal_types.insert(name.clone(), scoped_type(leaf.r#type, declaration_env));
                    static_defaults.push((
                        name.clone(),
                        Stmt::Assign {
                            lhs: LValue::Ident(name.clone()),
                            rhs,
                            nonblocking: false,
                        },
                    ));
                }
            }
        };
    let mut aggregate_epilogue = Vec::new();
    // A result of unpacked structure type assigned through the function's
    // name is assembled from its members when the body ends without
    // `return` (IEEE 1800-2023 13.4.1).
    let mut result_leaves = None;
    if dispatch.is_none()
        && let (Some(result), Some(r#type)) = (&return_var, &return_type)
        && r#type.is_unpacked_struct_in(&builder.session.types)
        && !constructor
    {
        let leaves = builder
            .declare_aggregate(&name, r#type, None)?
            .into_iter()
            .map(|(leaf, _)| leaf)
            .collect::<Vec<_>>();
        let record = r#type
            .unpacked_struct_in(&builder.session.types)
            .expect("unpacked structure result");
        initialize_members(record, &leaves, &mut aggregate_prologue);
        result_leaves = Some((result.clone(), leaves));
    }
    for (index, r#type) in &aggregate_formals {
        let param = &lowered_params[*index];
        let (name, source, direction) = (
            param.name.clone(),
            param.source_name.clone(),
            param.direction,
        );
        // The members of a reference formal are bound to the members of the
        // actual, also in the body that dispatches a virtual method.
        if dispatch.is_some() && !direction.is_reference() {
            continue;
        }
        let leaves = builder
            .declare_aggregate(&source, r#type, None)?
            .into_iter()
            .map(|(leaf, _)| leaf)
            .collect::<Vec<_>>();
        lowered_params[*index].leaves = leaves.clone();
        if direction.is_reference() {
            continue;
        }
        if direction.is_read() {
            aggregate_prologue.push(Stmt::AssignConcat {
                parts: leaves.iter().cloned().map(LValue::Ident).collect(),
                rhs: Expr::Ident(name.clone()),
                nonblocking: false,
            });
        } else {
            let record = r#type
                .unpacked_struct_in(&builder.session.types)
                .expect("unpacked structure formal");
            initialize_members(record, &leaves, &mut aggregate_prologue);
        }
        if direction.is_written() {
            aggregate_epilogue.push(Stmt::Assign {
                lhs: LValue::Ident(name),
                rhs: Expr::Concat(leaves.into_iter().map(Expr::Ident).collect()),
                nonblocking: false,
            });
        }
    }
    // The members of formals and of the result have the subroutine's
    // lifetime, like the formals themselves.
    builder.return_chandle = return_type
        .as_ref()
        .map(|ty| ty.is_chandle() && ty.unpacked_ranges.is_empty());
    let parameter_locals_end = builder.state.locals.len();
    let mut items = native.items.clone();
    let mut body = Vec::new();
    match dispatch {
        Some(targets) => body.push(dispatch_body(
            tree,
            &qualified_name,
            targets,
            &lowered_params,
            return_var.as_deref(),
        )),
        None => {
            if let (Some(class), Some(result), Some(this)) =
                (class, &return_var, lowered_params.first())
                && constructor
            {
                // IEEE 1800-2023 8.17 & Annex A.1.9 order:
                // 1) Result handle setup, program registration, hidden module handle.
                // 2) Unpack aggregate formals before leading declarations and `super.new`.
                // 3) Leading `block_item_declaration`s before an explicit `super.new`.
                // 4) `super.new(...)` (or `extends Base(...)` / implicit `super.new()`).
                // 5) Own class property declaration initializers, bound in class
                //    scope + `this` without constructor formals or locals in scope.
                // 6) Remaining statements of the `new()` body.
                let (leading_items, arguments) = match (
                    super_new(tree.declarations(), &items),
                    classes::base_arguments(tree, builder.session, &class.name),
                ) {
                    (Some(_), Some(_)) => {
                        return Err(unsupported(
                            "`super.new` in a class whose `extends` passes constructor arguments",
                        ));
                    }
                    (Some(_), None) if class.base.is_none() => {
                        return Err(unsupported("`super.new` in a class without a base"));
                    }
                    (Some((index, arguments)), None) => {
                        let leading = items.drain(..=index).take(index).collect::<Vec<_>>();
                        (leading, arguments)
                    }
                    (None, arguments) => (Vec::new(), arguments.unwrap_or_default()),
                };
                body.extend(builder.constructor_setup(class, &this.name, result));
                body.extend(aggregate_prologue);
                let leading_stmts = if leading_items.is_empty() {
                    Vec::new()
                } else {
                    control::validate_body(
                        tree.declarations(),
                        &leading_items,
                        &native.authored_statements,
                    )?;
                    let stmts = builder.native_body_machine(&leading_items)?;
                    reject_escaped_places(&stmts)?;
                    stmts
                };
                let super_stmts = builder.constructor_super_new(class, &this.name, arguments)?;
                let property_inits =
                    builder.constructor_property_initializers_in_class_scope(class, &this.name)?;
                let statements = builder.native_body(&items, &native.authored_statements)?;
                check_constructor_const_assignments(
                    class,
                    &this.name,
                    &builder.dims.const_env,
                    &builder.tree.functions,
                    &[&leading_stmts, &super_stmts, &statements],
                )?;
                body.extend(leading_stmts);
                body.extend(super_stmts);
                body.extend(property_inits);
                body.extend(statements);
            } else {
                body.extend(aggregate_prologue);
                // Disabling a task ends all its active invocations (9.6.2).
                // Like a named block inside a task it needs a shared generation
                // and a separate snapshot for each suspended call.
                if builder.task_timing && class.is_none() {
                    let id = builder.block_id(native.tokens.start);
                    builder.named_blocks.push((name.clone(), id, false));
                }
                let mut statements = builder.native_body(&items, &native.authored_statements)?;
                if let Some((_, id, true)) = builder.named_blocks.pop() {
                    external_disables::timing_controls(
                        id,
                        &mut statements,
                        &mut builder.state.disables.epochs,
                    );
                    body.push(Stmt::Block {
                        id,
                        body: statements,
                    });
                } else {
                    body.extend(statements);
                }
            }
        }
    }
    if !aggregate_epilogue.is_empty() {
        // Copy the members back on every way out of the body, after the
        // value of a `return` is taken.
        before_returns(&mut body, &aggregate_epilogue, return_var.as_deref());
    }
    let mut result_members = Vec::new();
    if let Some((result, leaves)) = result_leaves {
        body.push(Stmt::Assign {
            lhs: LValue::Ident(result),
            rhs: Expr::Concat(leaves.iter().cloned().map(Expr::Ident).collect()),
            nonblocking: false,
        });
        result_members = leaves;
    }
    body.extend(aggregate_epilogue);
    if constructor_formal_scope {
        builder.pop_scope();
    }
    builder.pop_scope();
    // What follows reads the constants of the scope that declares the
    // subroutine: ending the class's scope restores them, and a body
    // started in a shared class scope has them from before it (see
    // `ClassScope`), the scope ending with the builder.
    let declaration_constants = match class_scope {
        Some(class_scope) => class_scope.outer_env.clone(),
        None => {
            if class.is_some() {
                builder.pop_scope();
            }
            builder.dims.const_env.clone()
        }
    };
    // The locals of the array locator calls of the body are its own, as
    // automatic as the rest of them (IEEE 1800-2023 7.12).
    builder.flush_locator_locals();
    let static_types: HashMap<String, Type> = builder
        .state
        .statics
        .split_off(first_static)
        .into_iter()
        .collect();
    let statics = static_types.keys().cloned().collect::<HashSet<_>>();
    // A constructor's `return;` returns the object (IEEE 1800-2023 8.7).
    if return_var.is_some() && !constructor {
        let mut expressionless = false;
        for stmt in &body {
            stmt.walk(&mut |stmt| expressionless |= matches!(stmt, Stmt::Return(None)));
        }
        if expressionless {
            return Err(unsupported("expressionless function return"));
        }
    }
    let mut subroutine = Subroutine {
        name: qualified_name,
        is_task: native.kind == celox_sv_syntax::SubroutineKind::Task,
        automatic: builder.automatic,
        automatic_locals: builder.state.locals[first_local..]
            .iter()
            .enumerate()
            .filter(|(index, local)| {
                if first_local + index < parameter_locals_end {
                    builder.automatic
                } else {
                    !statics.contains(&local.name)
                }
            })
            .map(|(_, local)| local.name.clone())
            .collect(),
        persistent_locals: Vec::new(),
        return_type: return_type
            .map(|r#type| interface_type(builder.session, tree, r#type, declaration_env, item)),
        params: lowered_params,
        return_var,
        result_leaves: result_members,
        body,
        sensitivity_body: std::mem::take(&mut builder.sensitivity_body),
        class_member: class.is_some(),
    };
    for stmt in subroutine
        .body
        .iter_mut()
        .chain(&mut subroutine.sensitivity_body)
    {
        qualify_stmt(item, stmt);
        substitute_stmt_constants(tree, builder.session, stmt, declaration_env, literals);
    }
    for param in &mut subroutine.params {
        if let Some(default) = &mut param.default {
            item.expr(default);
            *default = substitute_expr_constants_with_parameter_literals(
                tree,
                builder.session,
                default.clone(),
                &item.env,
                literals,
            );
        }
    }
    // The statics of a task that may suspend are shared by activations
    // that overlap in time (IEEE 1800-2023 6.21, 13.3.1): another call may
    // write one between the declaration and a read, so each keeps its value.
    let mut suspends = false;
    let mut driver_storage = HashSet::default();
    let mut driver_targets = HashSet::default();
    if subroutine.is_task {
        for stmt in &subroutine.body {
            // Blocking scheduler operations, such as `semaphore.get()`, are
            // evaluated calls.
            stmt.walk(&mut |stmt| {
                // A procedural driver continues reading and overriding the
                // task's static storage after the call returns (10.6.1).
                match stmt {
                    Stmt::ProceduralAssign { lhs, rhs } => {
                        driver_targets.insert(lhs.name().to_owned());
                        driver_storage.insert(lhs.name().to_owned());
                        procedural_assigns::reads(rhs, &mut |name| {
                            driver_storage.insert(name.to_owned());
                        });
                    }
                    Stmt::Deassign { lhs } => {
                        driver_storage.insert(lhs.name().to_owned());
                    }
                    _ => {}
                }
                suspends |= events::blocks(stmt)
                    || matches!(
                        stmt,
                        Stmt::Delay { .. }
                            | Stmt::WaitEvent(_)
                            | Stmt::WaitImplicit { .. }
                            | Stmt::Wait(_)
                            | Stmt::AssertionRegion { .. }
                            | Stmt::WaitFork
                            | Stmt::Fork { .. }
                            | Stmt::Call { .. }
                    );
            });
        }
    }
    if !builder.state.constant_evaluation {
        let retain_result = !builder.automatic
            && lifetimes::check_static_result(
                tree,
                builder.session,
                &declaration_constants,
                &builder.state.locals[first_local..],
                &subroutine,
                builder.state.subroutine_directions,
            )
            .is_err();
        // A static that a hierarchical name reaches keeps its value and is
        // initialized once, before simulation starts, whether or not the
        // subroutine reads it (IEEE 1800-2023 6.21, 23.6).
        let referenced = builder
            .state
            .subroutine_statics
            .get(&subroutine.name)
            .map(|statics| {
                statics
                    .iter()
                    .filter(|(source, _)| static_references::referenced(tree, &name, source))
                    .map(|(_, (unique, _))| unique.clone())
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();
        // Keep scratch arrays/bitwise result proofs on the existing temporary path.
        let retained_types = static_types
            .iter()
            .filter(|(name, _)| {
                suspends
                    || referenced.contains(*name)
                    || driver_storage.contains(*name)
                    || lifetimes::check_subroutine_statics(
                        tree,
                        builder.session,
                        &subroutine,
                        &declaration_constants,
                        &builder.state.locals[first_local..],
                        &std::iter::once((*name).clone()).collect(),
                        builder.state.subroutine_directions,
                    )
                    .is_err()
            })
            .map(|(name, ty)| (name.clone(), ty.clone()))
            .collect::<HashMap<_, _>>();
        // The initializer of a static local runs once, before simulation
        // starts, whatever it calls (IEEE 1800-2023 6.8, 6.21), unless it
        // reads a formal or an automatic local.
        let formals = subroutine
            .params
            .iter()
            .map(|param| param.name.clone())
            .chain(subroutine.return_var.clone())
            .collect::<Vec<_>>();
        let (mut kept, initializers) = lifetimes::keep_static_locals(
            tree,
            builder.session,
            &retained_types,
            builder.state.subroutine_directions,
            std::iter::once((&mut subroutine.body, false)),
            &statics,
            &formals,
            // A static that a hierarchical name reaches keeps its value even
            // where the subroutine does not read it.
            suspends || !referenced.is_empty() || !driver_storage.is_empty(),
        )?;
        if retain_result {
            kept.extend(subroutine.return_var.clone());
        }
        for param in &subroutine.params {
            if !subroutine.automatic_locals.contains(&param.name)
                && (driver_storage.contains(&param.name)
                    || (param.direction == ParamDirection::Output
                        && lifetimes::output_retains_value(
                            &subroutine,
                            &param.name,
                            builder.state.subroutine_directions,
                        )))
            {
                kept.push(param.name.clone());
            }
        }
        // Overlapping calls of a task that suspends share its static formals
        // (IEEE 1800-2023 13.3.2). Declare the storage with the task
        // when callers in different modules can reach the same instance.
        let shared_scope = builder.session.binds_virtual_methods
            || tree.root_unit().ok().is_none_or(|unit| {
                matches!(
                    unit.kind,
                    celox_sv_syntax::UnitKind::Package | celox_sv_syntax::UnitKind::Interface
                )
            });
        if suspends && shared_scope {
            for param in &subroutine.params {
                if matches!(
                    param.direction,
                    ParamDirection::Input | ParamDirection::Output | ParamDirection::Inout
                ) && !subroutine.automatic_locals.contains(&param.name)
                    && !kept.contains(&param.name)
                    // An unpacked structure or array formal keeps its
                    // members or elements apart, which the scope does not
                    // declare as variables.
                    && param.leaves.is_empty()
                    && param.r#type.structure_leaves().is_empty()
                    && param.r#type.unpacked_ranges().is_empty()
                {
                    kept.push(param.name.clone());
                }
            }
        }
        // A declaration initializer may call the subroutine before a static
        // local's explicit initializer runs. Its default storage already exists.
        for name in &kept {
            if let Some(storage) = static_types
                .get(name)
                .and_then(Type::container)
                .filter(|s| s.fixed.is_some())
            {
                static_defaults.push((
                    name.clone(),
                    Stmt::Assign {
                        lhs: LValue::Ident(name.clone()),
                        rhs: containers::fixed_default(storage),
                        nonblocking: false,
                    },
                ));
            }
        }
        for (name, mut init) in static_defaults {
            if !kept.contains(&name) {
                kept.push(name);
            }
            qualify_stmt(item, &mut init);
            builder
                .state
                .static_initializers
                .push(StaticInitializer::StorageDefault(init));
        }
        for mut initializer in initializers {
            if matches!(
                &initializer,
                Stmt::Assign { lhs: LValue::Ident(name), .. } if builder.static_array_locals.contains(name)
            ) {
                continue;
            }
            qualify_stmt(item, &mut initializer);
            substitute_stmt_constants(
                tree,
                builder.session,
                &mut initializer,
                declaration_env,
                literals,
            );
            builder
                .state
                .static_initializers
                .push(StaticInitializer::Declaration(initializer));
        }
        for name in &kept {
            let ty = static_types
                .get(name)
                .or_else(|| formal_types.get(name))
                .expect("function storage has a local type");
            builder.state.statics.push((name.clone(), ty.clone()));
        }
        subroutine.persistent_locals = kept;

        // A procedural continuous assignment overrides copy-in too (10.6.1,
        // 13.5.1). Pass the evaluated actual or default through a temporary
        // so the write to the shared formal goes through the same guard as
        // an ordinary assignment, for both inline and out-of-line calls.
        if !builder.automatic && !driver_targets.is_empty() {
            let mut copy_in = Vec::new();
            let mut copy_out = Vec::new();
            builder.push_scope();
            for param in &mut subroutine.params {
                if !param.direction.is_read() || !driver_targets.contains(&param.name) {
                    continue;
                }
                let temp = builder.declare("%copy_in", formal_types[&param.name].clone());
                subroutine.automatic_locals.push(temp.clone());
                let storage = std::mem::replace(&mut param.name, temp.clone());
                copy_in.push(Stmt::Assign {
                    lhs: LValue::Ident(storage.clone()),
                    rhs: Expr::Ident(temp.clone()),
                    nonblocking: false,
                });
                if param.direction.is_written() {
                    copy_out.push(Stmt::Assign {
                        lhs: LValue::Ident(temp),
                        rhs: Expr::Ident(storage),
                        nonblocking: false,
                    });
                }
            }
            builder.pop_scope();
            subroutine.body.splice(..0, copy_in);
            if !copy_out.is_empty() {
                before_returns(&mut subroutine.body, &copy_out, None);
                subroutine.body.extend(copy_out);
            }
        }
    }
    Ok(subroutine)
}
