//! Module declarations, ports, signals, and syntax-node lookup.

use super::*;

pub(super) fn port_variable(
    declarations: &celox_sv_syntax::Declarations,
    native: &celox_sv_syntax::Port,
    direction: PortDirection,
    inherited_variable: bool,
) -> bool {
    // An output with an explicit data type defaults to a variable;
    // input/inout and implicitly typed outputs default to nets unless
    // `var` is present (IEEE 1800-2023 23.2.2.3).
    let typed_output = direction == PortDirection::Output
        && native.net_type.is_none()
        && native.data_type.is_some_and(|id| {
            !matches!(
                declarations.data_type(id).kind,
                celox_sv_syntax::DataTypeKind::Implicit
            )
        });
    native.variable
        || direction == PortDirection::Ref
        || typed_output
        || (direction == PortDirection::Output
            && native.net_type.is_none()
            && native.direction.is_none()
            && native.data_type.is_none()
            && inherited_variable)
}

pub(super) fn ports_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    selected: Option<&port_owners::Selection<'_>>,
) -> Result<Vec<Port>, AnalyzerError> {
    let mut ports = Vec::new();
    let mut inherited_direction = PortDirection::Unspecified;
    let mut inherited_type = Type::implicit();
    let mut inherited_variable = false;
    let mut inherited_unresolved = false;
    let mut inherited_resolution = NetResolution::Wire;
    let mut inherited_drive = NetDrive::None;
    let mut inherited_net_kind = NetKind::Wire;
    // A port type names a type visible in the design element (IEEE
    // 1800-2023 6.18, 23.2.2).
    let declarations = types::scope_type_declarations(syntax_tree)?;
    for native in port_owners::scope(selected, syntax_tree)? {
        let direction = native
            .direction
            .map(type_binding::port_direction)
            .unwrap_or(inherited_direction);
        let explicit = matches!(native.kind, celox_sv_syntax::PortKind::Explicit { .. });
        // An interconnect port has no data type (23.2.2.3): only the
        // signing and packed dimensions of an implicit data type may
        // be authored.
        if native.net_type.as_deref() == Some("interconnect")
            && native.data_type.is_some_and(|id| {
                !matches!(
                    syntax_tree.declarations().data_type(id).kind,
                    celox_sv_syntax::DataTypeKind::Implicit
                )
            })
        {
            return Err(unsupported("interconnect port with a data type"));
        }
        // The self-determined type of the expression of an explicitly named
        // port is the port's type (IEEE 1800-2023 23.2.2.2), which takes the
        // module's declarations: see `ScopeElaboration::ports_and_signals`.
        // A port without an expression connects nothing.
        let expression = match &native.kind {
            celox_sv_syntax::PortKind::Explicit { expression, .. } => Some(*expression),
            _ => None,
        };
        let base = match expression {
            Some(_) => Type::new(TypeKind::Logic),
            None => match type_binding::port_type(
                native,
                syntax_tree,
                session,
                const_env,
                type_aliases,
                &declarations,
            )? {
                Some(ty) => ty,
                None if native.data_type.is_none() => inherited_type.clone(),
                None => return Err(unsupported("unsupported port data type")),
            },
        };
        if !type_binding::declared_port_range_matches(
            native.declared_type,
            &base,
            syntax_tree,
            session,
            const_env,
            type_aliases,
        )? {
            return Err(AnalyzerError::Parse(format!(
                "the ranges of a non-ANSI port declaration and its net or variable \
                 declaration of `{}` differ",
                native_port_name(native)?
            )));
        }
        inherited_direction = direction;
        inherited_type = base.clone();
        // A range of the port may name a constant that is no parameter of
        // the module, such as a member of an enumeration of a package the
        // header imports (IEEE 1800-2023 26.4): take its value here, as for
        // a variable of the module.
        let bound_ty = if direction == PortDirection::Ref {
            let mut context = PackedDimensions::new(HashMap::default(), const_env, type_aliases);
            context.type_declarations = Some(declarations.clone());
            containers::with_dimensions(base, &native.dimensions, syntax_tree, session, &context)?
        } else {
            type_with_unpacked_ranges(
                base,
                constant_binding::unpacked_ranges(
                    &native.dimensions,
                    syntax_tree,
                    session,
                    const_env,
                    type_aliases,
                )?,
            )?
        };
        let mut ty = procedural::scoped_type(bound_ty, const_env);
        // The port is declared in this scope: its type is the one the
        // scope's constants give it.
        semantic_types::bind_declared(
            &mut session.types,
            &syntax_tree.functions,
            &mut ty,
            const_env,
        );
        if ty.container().is_some() && direction != PortDirection::Ref {
            return Err(unsupported("dynamic container port"));
        }
        if ty.kind() == TypeKind::Event && direction != PortDirection::Ref {
            return Err(unsupported("event port"));
        }
        if ty.is_unpacked_union() && ty.plain_union_identity().is_none() {
            return Err(unsupported("tagged unpacked union port"));
        }
        if ty.is_unpacked_struct_in(&session.types) {
            // A port carries bits, not the heap handle of a container
            // member.
            if ty
                .unpacked_struct_in(&session.types)
                .is_some_and(|aggregate| aggregate.holds_container())
            {
                return Err(unsupported(
                    "unpacked structure with a dynamic array, queue or associative array member on a port",
                ));
            }
            if ty
                .unpacked_struct_in(&session.types)
                .is_some_and(|aggregate| aggregate.has_array_members())
            {
                return Err(unsupported("unpacked structure array members on a port"));
            }
            if !ty.unpacked_ranges.is_empty() {
                // Use the same storage as the connected variable. A fixed
                // sequence is a value, with the first item at index zero
                // of its storage regardless of its declared bounds (7.6).
                let dims = PackedDimensions::new(HashMap::default(), const_env, type_aliases);
                ty = unpacked_structs::array_storage(ty, syntax_tree, &session.types, &dims)?;
                if direction == PortDirection::Ref {
                    return Err(unsupported("array of unpacked structures on a ref port"));
                }
            } else if ty
                .unpacked_struct_in(&session.types)
                .is_some_and(|aggregate| {
                    aggregate.leaves().iter().any(|leaf| leaf.default.is_some())
                })
            {
                return Err(unsupported(
                    "unpacked structure member initial values on a port",
                ));
            }
            if direction == PortDirection::Inout {
                return Err(unsupported("unpacked structure inout port"));
            }
            if native.default.is_some() {
                return Err(unsupported("unpacked structure port default"));
            }
        }
        let variable = port_variable(
            syntax_tree.declarations(),
            native,
            direction,
            inherited_variable,
        );
        // The initializer of a variable output port initializes the
        // variable (IEEE 1800-2023 23.2.2.2), as a variable declaration
        // assignment does: see `procedural::port_initializers`. It is no
        // default of the port.
        let initialized_output = direction == PortDirection::Output && variable;
        let default = native
            .default
            .filter(|_| !initialized_output)
            .map(|value| {
                if direction != PortDirection::Input {
                    return Err(unsupported("default value on a non-input port"));
                }
                if !ty.unpacked_ranges().is_empty() {
                    let name = native_port_name(native)?;
                    let mut dimensions =
                        PackedDimensions::new(HashMap::default(), const_env, type_aliases);
                    let shape = procedural::dimensions_from_type(&ty);
                    array_compatibility::note_packed_initializer(
                        syntax_tree,
                        session,
                        value,
                        &shape,
                        &dimensions,
                    );
                    dimensions.insert(name.clone(), shape);
                    let expression = expression_binding::expression(
                        value,
                        syntax_tree.declarations(),
                        &LValue::Ident(name),
                        syntax_tree,
                        session,
                        &dimensions,
                    )?;
                    let value = fold_const_integral_expr_preserving_mask(
                        syntax_tree,
                        session,
                        expression,
                        const_env,
                    );
                    return expr_to_const(session, value)
                        .ok_or_else(|| unsupported("nonconstant unpacked input port default"));
                }
                constant_binding::expression(
                    value,
                    syntax_tree.declarations(),
                    syntax_tree,
                    session,
                    const_env,
                    type_aliases,
                )?
                .ok_or_else(|| unsupported("nonconstant input port default"))
            })
            .transpose()?;
        inherited_variable = variable;
        inherited_unresolved = if let Some(net_type) = &native.net_type {
            net_type == "uwire"
        } else if native.direction.is_some() || variable {
            false
        } else {
            inherited_unresolved
        };
        inherited_resolution = if let Some(net_type) = &native.net_type {
            NetResolution::of(net_type)
        } else if native.direction.is_some() || variable {
            NetResolution::Wire
        } else {
            inherited_resolution
        };
        inherited_drive = if let Some(net_type) = &native.net_type {
            match net_type.as_str() {
                "tri0" => NetDrive::Pull(false),
                "tri1" => NetDrive::Pull(true),
                "supply0" => NetDrive::Supply(false),
                "supply1" => NetDrive::Supply(true),
                "trireg" => NetDrive::Charge(ChargeStrength::Medium),
                _ => NetDrive::None,
            }
        } else if native.direction.is_some() || variable {
            NetDrive::None
        } else {
            inherited_drive
        };
        inherited_net_kind = if let Some(net_type) = &native.net_type {
            NetKind::of(net_type)
        } else if native.direction.is_some() || variable {
            NetKind::Wire
        } else {
            inherited_net_kind
        };
        let port_site = procedural::source_span_in(native.tokens, syntax_tree.declarations());
        let mut port = Port::new(
            native_port_name(native)?,
            direction,
            ty,
            !explicit && !variable,
        )
        .with_const(native.constant)
        .with_unresolved_net(inherited_unresolved)
        .with_net_resolution(inherited_resolution)
        .with_net_drive(inherited_drive)
        .with_net_kind(inherited_net_kind)
        .with_default(default)
        .with_expression(expression.flatten())
        .with_site(port_site);
        port.randomizable = variable && direction != PortDirection::Input && !native.constant;
        ports.push(port);
    }
    Ok(ports)
}

fn native_port_name(port: &celox_sv_syntax::Port) -> Converted<String> {
    match &port.kind {
        celox_sv_syntax::PortKind::Named(name)
        | celox_sv_syntax::PortKind::Explicit { name, .. } => {
            Ok(instances::normalize_identifier(&name.spelling))
        }
        _ => Err(AnalyzerError::Parse(
            "native ANSI port has a non-ANSI name".into(),
        )),
    }
}

/// The positional interface of a module: its ports in declaration order and
/// its overridable value parameters: in the header when present, otherwise body.
pub(super) fn module_interface_from_scope(
    syntax_tree: &AnalysisContext<'_>,
) -> Result<ModuleInterface, AnalyzerError> {
    let ports = port_owners::scope(None, syntax_tree)?
        .into_iter()
        .filter(|port| {
            matches!(
                port.kind,
                celox_sv_syntax::PortKind::Named(_) | celox_sv_syntax::PortKind::Explicit { .. }
            )
        })
        .map(native_port_name)
        .collect::<Converted<Vec<_>>>()?;
    let mut parameters = Vec::new();
    if let Some(header) = syntax_tree
        .scope_handle()
        .unit(syntax_tree.declarations())
        .and_then(|unit| unit.parameters.as_ref())
    {
        parameters.extend(
            header
                .iter()
                .filter(|parameter| !parameter.local)
                .map(|parameter| instances::normalize_identifier(&parameter.name.spelling)),
        );
    } else {
        for id in syntax_tree.body_membership()? {
            if let celox_sv_syntax::BodyItemKind::Parameter(id) =
                syntax_tree.declarations().body_item(id).kind
            {
                parameters.extend(
                    syntax_tree
                        .declarations()
                        .parameter_declaration(id)
                        .parameters
                        .iter()
                        .filter(|parameter| {
                            !parameter.local
                                && matches!(
                                    parameter.kind,
                                    celox_sv_syntax::ParameterKind::Value { .. }
                                )
                        })
                        .map(|parameter| instances::normalize_identifier(&parameter.name.spelling)),
                );
            }
        }
    }
    Ok(ModuleInterface { ports, parameters })
}

pub(super) fn parameters_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    type_aliases: &TypeAliases,
    base_const_env: &ConstEnv,
    parameter_overrides: &HashMap<String, ConstExpr>,
) -> Result<Vec<Parameter>, AnalyzerError> {
    let mut parameters = Vec::new();
    let mut environment = parameters::ParameterEnvironment::new(
        syntax_tree,
        session,
        &parameters,
        base_const_env,
        &parameters::ownership::scope_names(syntax_tree)?,
    );
    let header = syntax_tree
        .scope_handle()
        .unit(syntax_tree.declarations())
        .and_then(|unit| unit.parameters.as_ref());
    let body_parameters_are_local = parameters::body_parameters_are_local(syntax_tree);
    if let Some(header) = header {
        let values = header
            .iter()
            .filter(|parameter| {
                matches!(parameter.kind, celox_sv_syntax::ParameterKind::Value { .. })
            })
            .collect::<Vec<_>>();
        for values in values.chunk_by(|a, b| {
            let celox_sv_syntax::ParameterKind::Value {
                data_type: left, ..
            } = a.kind
            else {
                unreachable!()
            };
            let celox_sv_syntax::ParameterKind::Value {
                data_type: right, ..
            } = b.kind
            else {
                unreachable!()
            };
            left == right && a.local == b.local
        }) {
            parameters::parameters_from_native_with_environment(
                values,
                syntax_tree,
                session,
                &mut parameters,
                values[0].local,
                base_const_env,
                type_aliases,
                parameter_overrides,
                &mut environment,
            )?;
        }
    }
    for id in syntax_tree.body_membership()? {
        let celox_sv_syntax::BodyItemKind::Parameter(id) =
            syntax_tree.declarations().body_item(id).kind
        else {
            continue;
        };
        let values = syntax_tree
            .declarations()
            .parameter_declaration(id)
            .parameters
            .iter()
            .filter(|parameter| {
                matches!(parameter.kind, celox_sv_syntax::ParameterKind::Value { .. })
            })
            .collect::<Vec<_>>();
        let local =
            body_parameters_are_local || values.first().is_some_and(|parameter| parameter.local);
        parameters::parameters_from_native_with_environment(
            &values,
            syntax_tree,
            session,
            &mut parameters,
            local,
            base_const_env,
            type_aliases,
            parameter_overrides,
            &mut environment,
        )?;
    }

    Ok(parameters)
}

pub(super) fn signals_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
) -> Result<Vec<Signal>, AnalyzerError> {
    signals_from_scope_with_declaration_ranges(syntax_tree, session, const_env, type_aliases, false)
}

pub(super) fn signals_from_scope_with_declaration_ranges(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    preserve_parameters: bool,
) -> Result<Vec<Signal>, AnalyzerError> {
    let items = generate::items(syntax_tree, session, const_env, type_aliases)?;
    signals_from_items(
        syntax_tree,
        session,
        items.iter(),
        type_aliases,
        preserve_parameters,
    )
}

pub(super) fn signals_from_items<'a>(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    items: impl Iterator<Item = &'a generate::Item>,
    type_aliases: &TypeAliases,
    preserve_parameters: bool,
) -> Result<Vec<Signal>, AnalyzerError> {
    let mut signals = Vec::new();
    // A variable or net type names a type visible in the design element or
    // in its generate block, whose typedefs `item` binds (IEEE 1800-2023
    // 6.18).
    let declarations = types::scope_type_declarations(syntax_tree)?;
    for item in items {
        let mut env = std::borrow::Cow::Borrowed(&*item.env);
        let syntax_tree = &item.scoped(syntax_tree);
        if preserve_parameters {
            let names = env.keys().cloned().collect::<Vec<_>>();
            for name in names {
                env.to_mut().remove(&local_parameter_marker(&name));
            }
        }
        let syntax_tree = &item.enter(syntax_tree);
        let start = signals.len();
        signals_from_body_item(
            item.id,
            syntax_tree,
            session,
            &item.type_aliases(type_aliases),
            Some(&declarations),
            &env,
            None,
            &mut signals,
        )?;
        for signal in &mut signals[start..] {
            signal.name = item.name(&signal.name);
        }
    }
    signals.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(name) = signals
        .windows(2)
        .find(|pair| pair[0].name == pair[1].name)
        .map(|pair| pair[0].name.clone())
    {
        return Err(AnalyzerError::Unsupported(format!(
            "duplicate internal signal `{name}`"
        )));
    }
    Ok(signals)
}

/// The variables `signals` declared so far, as the scope of a type operator
/// applied to an expression (IEEE 1800-2023 6.23). Boxed: the recursion of
/// class specializations goes through the caller.
pub(super) fn declared_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    signals: &[Signal],
) -> Box<PackedDimensions> {
    // Each variable is bound where it is declared, here.
    let variables: HashMap<_, _> = signals
        .iter()
        .map(|signal| {
            (
                signal.name().to_string(),
                procedural::bound_dimensions_from_type(
                    signal.r#type(),
                    &tree.functions,
                    &mut session.types,
                    env,
                ),
            )
        })
        .collect();
    Box::new(PackedDimensions::new(variables, env, aliases))
}

/// The same declaration supplies a clocking connection's dimensions
/// and determines whether its fully bound name denotes a net.
fn clocking_sources<'a>(
    declared: &'a [Signal],
    ports: &'a [Port],
    imported: &'a scope::ScopeSymbols,
) -> impl Iterator<Item = (&'a str, &'a Type, bool)> {
    let signal = |s: &'a Signal| (s.name(), s.r#type(), s.is_net());
    declared
        .iter()
        .map(signal)
        .chain(
            ports
                .iter()
                .chain(&imported.ports)
                .map(|p| (p.name(), p.r#type(), p.is_net())),
        )
        .chain(
            imported
                .state_signals
                .iter()
                .chain(&imported.signals)
                .map(signal),
        )
}

/// Bind both the type of a clockvar and its output connection in the
/// scope of the clocking declaration (IEEE 1800-2023 14.5).
pub(super) fn clocking_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    declared: &[Signal],
    ports: &[Port],
) -> Box<PackedDimensions> {
    let mut scope = declared_scope(tree, session, env, aliases, declared);
    // Hierarchical names and interface members bind to signals
    // imported by the scope (14.5, 23.6).
    let imported = scope::imported(tree);
    for (name, ty, _) in clocking_sources(&[], ports, &imported) {
        if scope.get(name).is_none() {
            let dimensions = procedural::bound_dimensions_from_type(
                ty,
                &tree.functions,
                &mut session.types,
                env,
            );
            scope.insert(name.to_owned(), dimensions);
        }
    }
    scope
}

pub(super) fn signals_from_body_item(
    id: celox_sv_syntax::BodyItemId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    aliases: &TypeAliases,
    declarations: Option<&Arc<types::TypeDeclarations>>,
    env: &ConstEnv,
    selected_name: Option<&str>,
    signals: &mut Vec<Signal>,
) -> Converted<()> {
    use celox_sv_syntax::{BodyItemKind, DataDeclaration};
    let native = tree.declarations();
    let owner = native.body_item(id);
    // The state and previous inputs of the instances of a sequential UDP.
    if let BodyItemKind::LogicGate(gate) = &owner.kind
        && gate.user_defined
        && let Some(primitive) = primitives::primitive(native, &gate.kind)
        && (primitive.sequential || gate.delay.is_some())
    {
        let dimensions = declared_scope(tree, session, env, aliases, signals);
        for instance in &gate.instances {
            let count = comb_process::gate_instance_count(instance, tree, session, &dimensions)?;
            let delayed = count > 1 && gate.delay.is_some();
            let lanes = if let Some(name) = selected_name {
                // Internal state names end in `$<lane>$state`, `$<lane>$inputN`
                // or `$<lane>$delayed`. Look up only the requested lane.
                let Some(index) = name
                    .rsplit('$')
                    .nth(1)
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|&index| index < count)
                else {
                    continue;
                };
                index..index + 1
            } else {
                let state_signals = if primitive.sequential {
                    primitive.ports.len()
                } else {
                    0
                };
                let slots = count
                    .checked_mul(state_signals + usize::from(delayed))
                    .ok_or_else(|| {
                        unsupported("primitive state size exceeds addressable storage")
                    })?;
                instances::reserve_instances(signals, slots)?;
                0..count
            };
            for index in lanes {
                primitives::signals(
                    &primitives::base(gate, instance, index),
                    primitive,
                    delayed,
                    selected_name,
                    signals,
                );
            }
        }
        return Ok(());
    }
    // The event, the time and the sampled values of a clocking block.
    if let BodyItemKind::Clocking(clocking) = owner.kind {
        clocking::check_scope(tree, clocking)?;
        let Some(mut block) = clocking::block(native, clocking)? else {
            return Ok(());
        };
        let stored = || {
            block.vars.iter().filter(|var| {
                var.input.is_some() || var.drivers().next().is_some() || var.expression.is_some()
            })
        };
        let ports = if stored().any(|var| !signals.iter().any(|signal| signal.name() == var.signal))
        {
            ports_from_scope(tree, session, env, aliases, None)?
        } else {
            Vec::new()
        };
        let missing =
            stored().any(|var| clocking::signal_type(&var.signal, &ports, signals).is_none());
        // A query of one variable knows no variables declared before.
        let declared = if missing && selected_name.is_some() {
            signals_from_scope(tree, session, env, aliases)?
        } else {
            Vec::new()
        };
        let declared = if declared.is_empty() {
            &signals[..]
        } else {
            &declared[..]
        };
        let mut expressions = HashMap::default();
        if stored().any(|var| var.expression.is_some()) {
            let scope = clocking_scope(tree, session, env, aliases, declared, &ports);
            let imported = scope::imported(tree);
            for var in stored() {
                if let Some(id) = var.expression {
                    // Declarations precede function bodies. Discover return
                    // types and member shapes as for a data type query.
                    let context = dimensions::query_context_for_operand(id, tree, session, &scope)?;
                    let Some(ty) = type_binding::self_determined_type(
                        id,
                        tree.declarations(),
                        tree,
                        session,
                        &context,
                    ) else {
                        // Let elaboration resolve an as yet unbound path
                        // in the enclosing design.
                        if let Err(error) = expression_binding::bind(id, tree, session, &context) {
                            if imported.declarations_only
                                && interface_ast::hierarchical_reference(&error)
                            {
                                continue;
                            }
                            return Err(error);
                        }
                        return Err(unsupported(format!(
                            "type of input expression for clockvar `{}.{}`",
                            block.name, var.name
                        )));
                    };
                    if var.output.is_some() {
                        let parts = clocking::output_parts(var, tree, session, &scope)?;
                        // Resolve hierarchical names before deciding which
                        // operands need a continuous driver (14.5, 14.16).
                        for (index, part) in parts.iter().enumerate() {
                            if let Some((_, ty, true)) =
                                clocking_sources(declared, &ports, &imported)
                                    .find(|(name, _, _)| *name == part.name)
                            {
                                let driver = clocking::net_driver(&block.name, &var.name, index);
                                expressions.insert(driver, ty.clone());
                            }
                        }
                    }
                    expressions.insert(var.signal.clone(), ty);
                }
            }
        }
        block.bind_drivers(|name| expressions.contains_key(name));
        let declared = clocking::signals(
            &block,
            selected_name,
            &ports,
            declared,
            &expressions,
            &mut session.types,
        )?;
        signals.extend(declared);
        return Ok(());
    }
    let payload = match owner.kind {
        BodyItemKind::Data(id) => match native.data_declaration(id) {
            DataDeclaration::Variables(value) | DataDeclaration::Constructed(value) => {
                Some(value.tokens)
            }
            DataDeclaration::Unconverted(tokens) => Some(*tokens),
        },
        BodyItemKind::Net(id) => Some(native.net_declaration(id).tokens),
        BodyItemKind::Instance(id) => Some(native.instantiation(id).tokens),
        _ => None,
    };
    if payload
        .is_some_and(|tokens| tokens.start < owner.tokens.start || tokens.end > owner.tokens.end)
    {
        return Err(AnalyzerError::Parse(
            "native declaration payload is outside its body owner".into(),
        ));
    }
    let mut declared = match owner.kind {
        BodyItemKind::Data(id) => match tree.declarations().data_declaration(id) {
            DataDeclaration::Variables(value) | DataDeclaration::Constructed(value) => {
                if !value.var
                    && !value.constant
                    && matches!(
                        tree.declarations().data_type(value.data_type).kind,
                        celox_sv_syntax::DataTypeKind::Named(_)
                    )
                {
                    type_binding::alias_signals(
                        value,
                        tree,
                        session,
                        env,
                        aliases,
                        declarations,
                        selected_name,
                    )?
                } else {
                    // A type operator names the variables declared before.
                    let scope = matches!(
                        tree.declarations().data_type(value.data_type).kind,
                        celox_sv_syntax::DataTypeKind::TypeOf(_)
                    )
                    .then(|| declared_scope(tree, session, env, aliases, signals));
                    type_binding::local_signals(
                        value,
                        tree,
                        session,
                        env,
                        aliases,
                        declarations,
                        selected_name,
                        scope.as_deref(),
                    )?
                }
            }
            DataDeclaration::Unconverted(_) => {
                return Err(AnalyzerError::Parse(
                    "ordinary native data declaration is unexpectedly unconverted".into(),
                ));
            }
        },
        BodyItemKind::Net(id) => type_binding::net_signals(
            tree.declarations().net_declaration(id),
            tree,
            session,
            env,
            aliases,
            declarations,
            selected_name,
        )?,
        BodyItemKind::Instance(id) => {
            let declaration = tree.declarations().instantiation(id);
            let name = instances::normalize_identifier(&declaration.name.spelling);
            let mut values = Vec::new();
            if let Some(base) = aliases.get(&name) {
                let context = PackedDimensions::new(HashMap::default(), env, aliases);
                for variable in &declaration.instances {
                    let name = instances::normalize_identifier(&variable.name.spelling);
                    if selected_name.is_some_and(|selected| selected != name) {
                        continue;
                    }
                    let ty = type_with_unpacked_ranges(
                        base.clone(),
                        constant_binding::bind_unpacked_ranges(
                            &variable.dimensions,
                            tree,
                            session,
                            &context,
                        )?,
                    )?;
                    values.push(Signal::new(name, ty));
                }
            }
            values
        }
        BodyItemKind::Unconverted { .. } => classes::item_statics(id, tree, session, env, aliases)
            .into_iter()
            .filter(|property| selected_name.is_none_or(|selected| selected == property.variable))
            .map(|property| Signal::new(property.variable, property.r#type))
            .collect(),
        _ => Vec::new(),
    };
    let owner_site = procedural::source_span_in(owner.tokens, native);
    substitute_signal_local_constants(&mut declared, env);
    for mut signal in declared {
        if signal.site.is_none() {
            signal.site = owner_site.clone();
        }
        if !signal.r#type.is_unpacked_struct_in(&session.types) {
            signals.push(signal);
            continue;
        }
        if signal.is_net {
            return Err(unsupported("net of unpacked structure type").with_location(owner_site));
        }
        if signal.is_const {
            return Err(
                unsupported("const variable of unpacked structure type").with_location(owner_site)
            );
        }
        if signal.package_variable.is_some() || signal.hierarchical.is_some() {
            return Err(
                unsupported("shared variable of unpacked structure type").with_location(owner_site)
            );
        }
        if !signal.r#type.unpacked_ranges.is_empty() {
            let dims = PackedDimensions {
                const_env: env.clone().into(),
                ..Default::default()
            };
            signal.r#type =
                unpacked_structs::array_storage(signal.r#type, tree, &session.types, &dims)?;
            signals.push(signal);
            continue;
        }
        // The variable and its structure members only name its leaf
        // variables; they are not storage (see `unpacked_structs`).
        let leaves = signal
            .r#type
            .unpacked_struct_in(&session.types)
            .expect("checked above")
            .leaves();
        for (name, r#type) in unpacked_structs::aggregates(&signal.name, &signal.r#type) {
            signals.push(Signal::new(name, r#type).with_site(owner_site.clone()));
        }
        for leaf in leaves {
            signals.push(
                Signal::new(leaf.name(&signal.name), leaf.r#type).with_site(owner_site.clone()),
            );
        }
    }
    Ok(())
}

pub(super) fn substitute_signal_local_constants(signals: &mut [Signal], const_env: &ConstEnv) {
    for signal in signals {
        // The constants are those of the scope the type was bound in, so
        // their values leave its semantic type as it is.
        let shape = signal.r#type.shape_keeping_binding();
        for range in &mut shape.packed_ranges {
            range.left = substitute_dimension_constants(range.left.clone(), const_env);
            range.right = substitute_dimension_constants(range.right.clone(), const_env);
        }
        for range in &mut shape.unpacked_ranges {
            range.left = substitute_dimension_constants(range.left.clone(), const_env);
            range.right = substitute_dimension_constants(range.right.clone(), const_env);
            range.size = range
                .size
                .take()
                .map(|size| substitute_dimension_constants(size, const_env));
        }
    }
}
