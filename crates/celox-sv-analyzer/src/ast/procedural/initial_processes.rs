//! The `initial` and `final` processes of a scope and the initializers of its statics.
use super::*;

/// Every `initial` process of the active generate items.
/// The value of the initializer `native` of static property `target` of
/// class `owner`, bound in the scope of the class as its methods are (IEEE
/// 1800-2023 8.9, 8.25): its properties and methods hide the names of the
/// scope around it, a static property names the variable that holds it, and
/// a call of a static method calls that method. `dimensions` is the scope of
/// the class's bodies.
#[allow(clippy::too_many_arguments)]
pub(super) fn static_initializer(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    item: &generate::Item,
    owner: &str,
    type_aliases: &TypeAliases,
    dimensions: &PackedDimensions,
    native: celox_sv_syntax::ExprId,
    target: &LValue,
) -> Result<Expr, AnalyzerError> {
    let (env, aliases) = classes::specializations::scope(session, owner, &item.env, type_aliases);
    let class = classes::class(tree, session, owner, &env, &aliases)?;
    let mut builder = BodyBuilder::new(
        tree,
        session,
        dimensions,
        state,
        system_functions::Body::Initial,
    );
    builder.push_scope();
    builder.enter_class_scope(&class);
    let mut value = expression_binding::expression(
        native,
        tree.declarations(),
        target,
        tree,
        builder.session,
        &builder.dims,
    )?;
    builder.rename_expr(&mut value);
    builder.pop_scope();
    Ok(value)
}

pub(in crate::ast) fn initial_processes_from_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
) -> Result<(Vec<InitialProcess>, covergroup_sites::SiteParts), AnalyzerError> {
    initial_processes_of_classes(
        tree,
        session,
        const_env,
        packed_dimensions,
        parameter_literals,
        state,
        None,
    )
}

/// [`initial_processes_from_scope`], with `only_classes` the initializers
/// of the static properties of those classes alone (see
/// `Module::of_specializations`).
pub(in crate::ast) fn initial_processes_of_classes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    only_classes: Option<&HashSet<String>>,
) -> Result<(Vec<InitialProcess>, covergroup_sites::SiteParts), AnalyzerError> {
    let type_aliases = packed_dimensions.type_aliases.clone();
    // The declarations that sample the covergroup instance they construct
    // (see `covergroup_sites`), and their hidden variables.
    let mut sites = Vec::new();
    let mut parts = covergroup_sites::SiteParts::default();
    let root = tree;
    // Variable declaration initializers run before every `initial` and
    // `always` procedure (IEEE 1800-2023 10.5).
    let mut initializers = Vec::new();
    let mut processes = Vec::new();
    // So do the initializers of variable output ports (23.2.2.2), which
    // `ports_from_scope` allows on no other port but an input's default.
    let mut direction = None;
    let ports = if only_classes.is_some() {
        Vec::new()
    } else {
        port_owners::scope(None, tree)?
    };
    for native in ports {
        direction = native.direction.or(direction);
        if direction != Some(celox_sv_syntax::Direction::Output) {
            continue;
        };
        let (celox_sv_syntax::PortKind::Named(name)
        | celox_sv_syntax::PortKind::Explicit { name, .. }) = &native.kind
        else {
            continue;
        };
        let name = instances::normalize_identifier(&name.spelling);
        if let Some(storage) = packed_dimensions
            .get(&name)
            .and_then(|shape| shape.container())
            .filter(|ty| ty.fixed.is_some())
        {
            // A variable output has its own storage, even when a caller
            // connects an array that already has values (23.2.2.2).
            state
                .static_initializers
                .push(StaticInitializer::StorageDefault(Stmt::Assign {
                    lhs: LValue::Ident(name.clone()),
                    rhs: containers::fixed_default(storage),
                    nonblocking: false,
                }));
        }
        let Some(value) = native.default else {
            continue;
        };
        let mut stmt =
            declaration_initializer(tree, session, state, None, packed_dimensions, name, value)?;
        substitute_stmt_constants(tree, session, &mut stmt, const_env, parameter_literals);
        initializers.push(InitialProcess {
            creation_order: 0,
            site: process_site("port initializer", native.tokens, tree),
            condition: None,
            body: vec![stmt],
            kind: celox_design::ProcessKind::Initializer,
            validation_body: Vec::new(),
            synthetic: false,
            repeats: false,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
        });
    }
    let active = generate::items(tree, session, const_env, &type_aliases)?;
    let mut views = generate::ScopeViews::with_literals(packed_dimensions, parameter_literals);
    let mut clock_selections = ClockSelections::default();
    for (creation_order, item) in active.iter().enumerate() {
        let tree = &item.scoped(tree);
        if item.is_parameter_declaration(tree.declarations()) {
            continue;
        }
        let tree = &item.enter(tree);
        let mut assignments = Vec::new();
        if only_classes.is_none()
            && let celox_sv_syntax::BodyItemKind::Data(id) =
                tree.declarations().body_item(item.id).kind
        {
            let declaration = match tree.declarations().data_declaration(id) {
                celox_sv_syntax::DataDeclaration::Variables(value)
                | celox_sv_syntax::DataDeclaration::Constructed(value) => value,
                celox_sv_syntax::DataDeclaration::Unconverted(_) => {
                    return Err(unsupported("opaque declaration initializer"));
                }
            };
            for variable in &declaration.variables {
                let name = instances::normalize_identifier(&variable.name.spelling);
                if let Some(value) = variable.value {
                    assignments.push((name, Some(value), None));
                } else {
                    assignments.push((name, None, None));
                }
            }
        }
        // Static class properties are initialized like variables, in the
        // scope of the class that declares them (IEEE 1800-2023 8.9, 8.25).
        for property in classes::item_statics(item.id, tree, session, &item.env, &type_aliases) {
            if only_classes.is_some_and(|only| !only.contains(&property.owner)) {
                continue;
            }
            if let Some(value) = property.initializer {
                assignments.push((property.variable, Some(value), Some(property.owner)));
            } else if events::is_event(&property.r#type) {
                assignments.push((property.variable, None, Some(property.owner)));
            }
        }
        if !assignments.is_empty() {
            let (item_dimensions, literals) = views.get(item);
            let mut body = Vec::new();
            let first_site = sites.len();
            for (name, native, owner) in assignments {
                if let Some(storage) = item_dimensions
                    .get(&name)
                    .and_then(|shape| shape.container())
                    .filter(|ty| ty.fixed.is_some())
                {
                    // A declaration initializer may call a function that reads
                    // or writes an array declared later in the same scope.
                    let mut allocation = Stmt::Assign {
                        lhs: LValue::Ident(name.clone()),
                        rhs: containers::fixed_default(storage),
                        nonblocking: false,
                    };
                    qualify_stmt(item, &mut allocation);
                    state
                        .static_initializers
                        .push(StaticInitializer::StorageDefault(allocation));
                    if native.is_none() {
                        continue;
                    }
                }
                let Some(native) = native else {
                    if let Some(aggregate) = item_dimensions
                        .get(&name)
                        .and_then(|shape| shape.unpacked_struct_in(&session.types))
                    {
                        for leaf in aggregate.leaves() {
                            let target = leaf.name(&name);
                            if let Some(rhs) = leaf.storage_default() {
                                let mut init = Stmt::Assign {
                                    lhs: LValue::Ident(target),
                                    rhs,
                                    nonblocking: false,
                                };
                                qualify_stmt(item, &mut init);
                                state
                                    .static_initializers
                                    .push(StaticInitializer::StorageDefault(init));
                            } else if let Some(rhs) = leaf.default {
                                body.push(Stmt::Assign {
                                    lhs: LValue::Ident(target),
                                    rhs,
                                    nonblocking: false,
                                });
                            }
                        }
                        continue;
                    }
                    // Each declaration of an event creates a synchronization
                    // object (IEEE 1800-2023 15.5).
                    if owner.is_none() {
                        let Some(shape) = item_dimensions.get(&name).filter(|shape| {
                            expression_binding::objects::shape_class(
                                shape,
                                tree,
                                session,
                                item_dimensions,
                            )
                            .as_deref()
                                == Some(events::CLASS)
                        }) else {
                            continue;
                        };
                        if !shape.unpacked.is_empty() || shape.container().is_some() {
                            return Err(unsupported("array of named events"));
                        }
                    }
                    body.push(Stmt::Assign {
                        lhs: LValue::Ident(name),
                        rhs: events::new_event(),
                        nonblocking: false,
                    });
                    continue;
                };
                if owner.is_none()
                    && let Some(stmts) = covergroup_sites::initializer(
                        tree,
                        session,
                        item_dimensions,
                        item,
                        creation_order,
                        &name,
                        native,
                        body.len(),
                        &mut sites,
                        &mut parts.signals,
                    )?
                {
                    body.extend(stmts);
                    continue;
                }
                let scoped = owner.as_ref().map(|owner| {
                    classes::specializations::body_scope(session, owner, item_dimensions, literals)
                });
                let (item_dimensions, literals) = match &scoped {
                    Some((dimensions, literals)) => (dimensions, literals),
                    None => (item_dimensions, &**literals),
                };
                let mut stmt = declaration_initializer(
                    tree,
                    session,
                    state,
                    owner.as_deref().map(|owner| (item, owner, &*type_aliases)),
                    item_dimensions,
                    name,
                    native,
                )?;
                // The parameters of the class are its own constants.
                if scoped.is_some() {
                    substitute_stmt_constants(
                        tree,
                        session,
                        &mut stmt,
                        &item_dimensions.const_env,
                        literals,
                    );
                }
                body.push(stmt);
            }
            let (_, literals) = views.get(item);
            for stmt in &mut body {
                substitute_stmt_constants(tree, session, stmt, &item.env, literals);
                qualify_stmt(item, stmt);
                substitute_stmt_constants(tree, session, stmt, const_env, parameter_literals);
            }
            // The `ref` actuals of the sites, as their initializers read them
            // (19.3).
            for site in &mut sites[first_site..] {
                parts
                    .references
                    .extend(site.bind(&mut body, root, session, &active, &mut views)?);
            }
            if !body.is_empty() {
                initializers.push(InitialProcess {
                    creation_order,
                    site: process_site(
                        "declaration initializer",
                        tree.declarations().body_item(item.id).tokens,
                        tree,
                    ),
                    condition: None,
                    body,
                    kind: celox_design::ProcessKind::Initializer,
                    validation_body: Vec::new(),
                    synthetic: false,
                    repeats: false,
                    assertion_clock_uses: AssertionClockUses::default(),
                    assertion_actions: false,
                    arms_before_initial: false,
                    deadline: None,
                });
            }
            for site in &sites[first_site..] {
                if !site.clocked() {
                    continue;
                }
                match covergroup_sites::sampler(
                    root,
                    session,
                    state,
                    &active,
                    &mut views,
                    const_env,
                    parameter_literals,
                    site,
                )? {
                    covergroup_sites::Sampler::Edge {
                        covergroup,
                        procedure,
                    } => parts.add(covergroup, procedure),
                    covergroup_sites::Sampler::Process(process) => processes.push(process),
                }
            }
            continue;
        }
        // The process of a clocking block, and the event it triggers (see
        // `clocking`).
        if let celox_sv_syntax::BodyItemKind::Clocking(clocking) =
            tree.declarations().body_item(item.id).kind
        {
            if !item.scope_name().is_empty() {
                return Err(unsupported("clocking block in a generate block"));
            }
            let Some(mut block) = clocking::block(tree.declarations(), clocking)? else {
                continue;
            };
            let event = block
                .declaration
                .event
                .ok_or_else(|| unsupported("default clocking (IEEE 1800-2023 14.12)"))?;
            let (item_dimensions, literals) = views.get(item);
            let mut builder = BodyBuilder::new(
                tree,
                session,
                item_dimensions,
                state,
                system_functions::Body::Process,
            );
            block.bind_drivers(|name| item_dimensions.get(name).is_some());
            let wait = builder.native_timing_control(event)?;
            let inputs = clocking::input_signals(&block, item_dimensions, &builder.session.types);
            let edges = clocking::edge_processes(&block, &wait, &inputs)?;
            let mut bodies = vec![(
                "clocking block",
                vec![Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body: clocking::process(&block, wait, &inputs),
                }],
            )];
            for edge in edges {
                bodies.push(("clocking block skew edge", vec![edge]));
            }
            // The signals that inputs of a delay skew sample, delayed.
            for var in &inputs {
                if let Some(value) = var.skew.delay() {
                    let ticks =
                        clocking::delay_ticks(value, tree, builder.session, item_dimensions)?;
                    let (first, round) = clocking::skew_process(var, ticks);
                    bodies.push((
                        "clocking block input skew",
                        vec![
                            first,
                            Stmt::Loop {
                                kind: LoopKind::Forever,
                                init: Vec::new(),
                                condition: None,
                                step: Vec::new(),
                                body: round,
                            },
                        ],
                    ));
                }
            }
            let mut init = vec![Stmt::Assign {
                lhs: LValue::Ident(block.name.clone()),
                rhs: events::new_event(),
                nonblocking: false,
            }];
            // A clockvar driving a net contributes Z until the first
            // synchronous drive (IEEE 1800-2023 14.16).
            for leaf in block.vars.iter().flat_map(|var| var.drivers()) {
                init.push(Stmt::Assign {
                    lhs: LValue::Ident(leaf.target().to_owned()),
                    rhs: Expr::Literal("'z".into()),
                    nonblocking: false,
                });
            }
            for stmt in bodies
                .iter_mut()
                .flat_map(|(_, body)| body.iter_mut())
                .chain(&mut init)
            {
                substitute_stmt_constants(tree, builder.session, stmt, &item.env, literals);
                qualify_stmt(item, stmt);
                substitute_stmt_constants(
                    tree,
                    builder.session,
                    stmt,
                    const_env,
                    parameter_literals,
                );
            }
            let site = |construct| {
                process_site(
                    construct,
                    tree.declarations().body_item(item.id).tokens,
                    tree,
                )
            };
            initializers.push(InitialProcess {
                creation_order,
                site: site("clocking block event"),
                condition: None,
                body: init,
                kind: celox_design::ProcessKind::Initializer,
                validation_body: Vec::new(),
                synthetic: true,
                repeats: false,
                assertion_clock_uses: AssertionClockUses::default(),
                assertion_actions: false,
                arms_before_initial: false,
                deadline: None,
            });
            for (construct, body) in bodies {
                processes.push(InitialProcess {
                    creation_order,
                    site: site(construct),
                    condition: None,
                    body,
                    kind: celox_design::ProcessKind::Regular,
                    validation_body: Vec::new(),
                    synthetic: true,
                    repeats: true,
                    assertion_clock_uses: AssertionClockUses::default(),
                    assertion_actions: false,
                    arms_before_initial: false,
                    deadline: None,
                });
            }
            continue;
        }
        // The process of each instance of a sequential UDP (see
        // `primitives`).
        if let celox_sv_syntax::BodyItemKind::LogicGate(gate) =
            &tree.declarations().body_item(item.id).kind
            && gate.user_defined
            && let Some(primitive) = primitives::primitive(tree.declarations(), &gate.kind)
            && primitive.sequential
        {
            let (item_dimensions, literals) = views.get(item);
            for instance in &gate.instances {
                let count =
                    comb_process::gate_instance_count(instance, tree, session, item_dimensions)?;
                let inputs =
                    primitives::inputs(gate, instance, count, tree, session, item_dimensions)?;
                let initial = match primitive.initial {
                    Some(value) => expression_binding::value(
                        value,
                        tree.declarations(),
                        tree,
                        session,
                        item_dimensions,
                    )?,
                    None => Expr::Literal("1'bx".into()),
                };
                instances::reserve_instances(&mut processes, count)?;
                for (index, inputs) in inputs.into_iter().enumerate() {
                    let mut body = primitives::process(
                        primitive,
                        &primitives::base(gate, instance, index),
                        inputs,
                        initial.clone(),
                    );
                    for stmt in &mut body {
                        substitute_stmt_constants(tree, session, stmt, &item.env, literals);
                        qualify_stmt(item, stmt);
                        substitute_stmt_constants(
                            tree,
                            session,
                            stmt,
                            const_env,
                            parameter_literals,
                        );
                    }
                    processes.push(InitialProcess {
                        creation_order,
                        site: process_site(
                            primitives::SEQUENTIAL_PROCESS,
                            tree.declarations().body_item(item.id).tokens,
                            tree,
                        ),
                        condition: None,
                        body,
                        kind: celox_design::ProcessKind::Regular,
                        validation_body: Vec::new(),
                        synthetic: false,
                        repeats: true,
                        assertion_clock_uses: AssertionClockUses::default(),
                        assertion_actions: false,
                        arms_before_initial: true,
                        deadline: None,
                    });
                }
            }
            continue;
        }
        let Some(procedure) = item.procedure(tree.declarations())? else {
            continue;
        };
        let construct = match procedure.kind {
            celox_sv_syntax::ProcedureKind::Initial => "initial",
            celox_sv_syntax::ProcedureKind::Final => "final",
            // An `always_ff` that runs as a process keeps its restrictions
            // (IEEE 1800-2023 9.2.2.4): see `timed_tasks::classify`, and
            // the checks of its drivers.
            celox_sv_syntax::ProcedureKind::AlwaysFf => "always_ff",
            celox_sv_syntax::ProcedureKind::AlwaysComb => "always_comb",
            celox_sv_syntax::ProcedureKind::AlwaysLatch => "always_latch",
            _ => "always",
        };
        let repeats = match procedure.kind {
            celox_sv_syntax::ProcedureKind::Initial | celox_sv_syntax::ProcedureKind::Final => {
                false
            }
            celox_sv_syntax::ProcedureKind::AlwaysComb
            | celox_sv_syntax::ProcedureKind::AlwaysLatch
                if validation::always_kind(procedure, tree.declarations())?
                    == validation::AlwaysKind::Process =>
            {
                true
            }
            celox_sv_syntax::ProcedureKind::AlwaysFf
                if validation::always_kind(procedure, tree.declarations())?
                    == validation::AlwaysKind::Process
                    || ff_process::always_falls_back_to_process(
                        procedure,
                        tree,
                        session,
                        views.get(item).0,
                    )? =>
            {
                true
            }
            celox_sv_syntax::ProcedureKind::Always
                if validation::always_kind(procedure, tree.declarations())?
                    == validation::AlwaysKind::Process
                    || ff_process::always_falls_back_to_process(
                        procedure,
                        tree,
                        session,
                        views.get(item).0,
                    )? =>
            {
                true
            }
            _ => continue,
        };
        let (item_dimensions, literals) = views.get(item);
        let (events, selections) = assertion_clock_uses(
            procedure,
            tree,
            item,
            item_dimensions,
            session,
            &mut clock_selections,
        );
        let is_final = procedure.kind == celox_sv_syntax::ProcedureKind::Final;
        let mut builder = BodyBuilder::new(
            tree,
            session,
            item_dimensions,
            state,
            if is_final {
                system_functions::Body::Final
            } else if repeats {
                system_functions::Body::Process
            } else {
                system_functions::Body::Initial
            },
        );
        builder.embedded =
            embedded::EmbeddedAssertions::of(procedure, tree, item, item_dimensions, &selections);
        if events.contains(&true) {
            builder.clock_assertion_calls = Some(Vec::new());
        }
        let mut body = builder.process_body(procedure.body, procedure, item, literals)?;
        let mut monitors = match builder.embedded.take() {
            Some(embedded) => embedded.monitors(&mut body)?,
            None => Vec::new(),
        };
        let mut watchers = std::mem::take(&mut builder.disable_watchers);
        let mut clocks = std::mem::take(&mut builder.multiclock_watchers);
        let mut finals = std::mem::take(&mut builder.assertion_finals);
        let mut validation_body = if is_final {
            std::mem::take(&mut builder.sensitivity_body)
        } else {
            Vec::new()
        };
        let implicit = matches!(
            procedure.kind,
            celox_sv_syntax::ProcedureKind::AlwaysComb
                | celox_sv_syntax::ProcedureKind::AlwaysLatch
        );
        if implicit {
            let wait = timing::implicit_event_kind(&body, &builder.sensitivity_body, true);
            body.push(wait);
        }
        let mut body = if repeats {
            vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }]
        } else {
            body
        };
        if implicit {
            // Arm other processes before the first time-zero activation.
            body.insert(0, Stmt::DeferActive);
        }
        for stmt in body
            .iter_mut()
            .chain(&mut validation_body)
            .chain(watchers.iter_mut().flatten())
            .chain(clocks.iter_mut().flatten())
            .chain(monitors.iter_mut().flatten())
            .chain(finals.iter_mut().flatten())
        {
            substitute_stmt_constants(tree, builder.session, stmt, &item.env, literals);
            qualify_stmt(item, stmt);
            substitute_stmt_constants(tree, builder.session, stmt, const_env, parameter_literals);
        }
        // Each multiclock watcher has an explicit assertion clock.
        // References to the clock in its sampled operands are legal.
        for (watcher, explicit) in watchers
            .into_iter()
            .map(|watcher| (watcher, false))
            .chain(clocks.into_iter().map(|clock| (clock, true)))
        {
            processes.push(InitialProcess {
                creation_order,
                site: process_site(
                    if explicit {
                        "multiclocked sequence"
                    } else {
                        "disable iff"
                    },
                    tree.declarations().body_item(item.id).tokens,
                    tree,
                ),
                condition: None,
                body: watcher,
                kind: celox_design::ProcessKind::Regular,
                validation_body: Vec::new(),
                synthetic: true,
                repeats: false,
                assertion_clock_uses: AssertionClockUses {
                    events: Box::new([explicit]),
                    ..Default::default()
                },
                assertion_actions: false,
                arms_before_initial: false,
                deadline: None,
            });
        }
        // Procedure-local monitors and the end-of-simulation actions
        // of concurrent assertions run separately from the issuing process.
        for (body, kind) in monitors
            .into_iter()
            .map(|body| (body, celox_design::ProcessKind::Regular))
            .chain(
                finals
                    .into_iter()
                    .map(|body| (body, celox_design::ProcessKind::Final)),
            )
        {
            processes.push(InitialProcess {
                creation_order,
                site: process_site(
                    "concurrent assertion",
                    tree.declarations().body_item(item.id).tokens,
                    tree,
                ),
                condition: None,
                body,
                kind,
                validation_body: Vec::new(),
                synthetic: true,
                repeats: kind == celox_design::ProcessKind::Regular,
                assertion_clock_uses: AssertionClockUses::default(),
                assertion_actions: true,
                arms_before_initial: false,
                deadline: None,
            });
        }
        processes.push(InitialProcess {
            creation_order,
            site: process_site(
                construct,
                tree.declarations().body_item(item.id).tokens,
                tree,
            ),
            condition: None,
            body,
            kind: if is_final {
                celox_design::ProcessKind::Final
            } else {
                celox_design::ProcessKind::Regular
            },
            validation_body,
            synthetic: false,
            repeats,
            assertion_clock_uses: AssertionClockUses {
                events: events.into(),
                calls: builder.take_assertion_calls(item),
            },
            assertion_actions: builder.concurrent_assertion,
            arms_before_initial: false,
            deadline: None,
        });
    }
    // The covergroup types whose instances other `new`s construct, which
    // the bodies of the scope have all been bound for now (19.3).
    covergroup_sites::constructed(
        root,
        session,
        state,
        &active,
        &mut views,
        const_env,
        parameter_literals,
        packed_dimensions,
        &mut parts,
        &mut processes,
    )?;
    initializers.extend(processes);
    Ok((initializers, parts))
}

/// The names of the variables written by assignment statements.
pub(in crate::ast) fn written_names<'s>(
    stmts: impl IntoIterator<Item = &'s Stmt>,
) -> HashSet<String> {
    let mut names = HashSet::default();
    for stmt in stmts {
        stmt.walk(&mut |stmt| match stmt {
            Stmt::Assign { lhs, .. } => {
                names.insert(lhs.name().to_string());
            }
            Stmt::AssignConcat { parts, .. } => {
                names.extend(parts.iter().map(|part| part.name().to_string()));
            }
            _ => {}
        });
    }
    names
}

/// Where the first token of a native token range was invoked.
pub(crate) fn process_site(
    construct: &'static str,
    tokens: celox_sv_syntax::TokenRange,
    tree: &SyntaxTree,
) -> Option<crate::procedural::ProcessSite> {
    let native = tree.declarations();
    let token = native
        .token_slice()
        .get_range(tokens.range())?
        .find(|token| !token.is_trivia())?;
    let span = native.sources.invocation(token.origin);
    let file = native.sources.file(span.file);
    let (line, column) = file.line_column(span.start);
    Some(crate::procedural::ProcessSite {
        construct,
        path: file.path.clone(),
        line,
        column,
    })
}

/// The assignment of the initializer `native` of variable `name` of a
/// declaration, or of static property `name` of class `owner` declared by
/// `item` (see [`static_initializer`]).
fn declaration_initializer(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    owner: Option<(&generate::Item, &str, &TypeAliases)>,
    item_dimensions: &PackedDimensions,
    name: String,
    native: celox_sv_syntax::ExprId,
) -> Result<Stmt, AnalyzerError> {
    if let Some(target) = selected_unpacked_shape(&name, 0, item_dimensions) {
        let id = native;
        array_compatibility::check_native_unpacked_assignment(
            tree,
            session,
            id,
            &target,
            || format!("initializer of `{name}`"),
            item_dimensions,
        )?;
    }
    expression_binding::check_chandle_assignment(
        item_dimensions
            .get(&name)
            .is_some_and(|shape| shape.chandle && shape.unpacked.is_empty()),
        native,
        tree,
        tree.declarations(),
        item_dimensions,
        session,
    )?;
    let lhs = LValue::Ident(name);
    let rhs = match owner {
        Some((item, owner, type_aliases)) => static_initializer(
            tree,
            session,
            state,
            item,
            owner,
            type_aliases,
            item_dimensions,
            native,
            &lhs,
        )?,
        None => locators::with_locals(
            session,
            state.counter,
            state.locals,
            item_dimensions,
            |session, scope| {
                expression_binding::expression(
                    native,
                    tree.declarations(),
                    &lhs,
                    tree,
                    session,
                    scope,
                )
            },
        )?,
    };
    let LValue::Ident(name) = lhs else {
        unreachable!("an initializer target is a variable")
    };
    // A variable of unpacked structure type initializes its leaves.
    Ok(match unpacked_structs::targets(&name, item_dimensions) {
        Some(parts) => {
            unpacked_structs::check_assignment(&name, native, tree, session, item_dimensions)?;
            Stmt::AssignConcat {
                parts,
                rhs,
                nonblocking: false,
            }
        }
        None => Stmt::Assign {
            lhs: LValue::Ident(name),
            rhs,
            nonblocking: false,
        },
    })
}
