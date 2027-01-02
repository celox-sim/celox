//! Interface instances of a module, bound to their members and port connections.

use super::*;

impl ModuleBinding<'_> {
    /// Binds the interface instances of the module, those it declares directly and
    /// then those its generate constructs elaborate, in the order they are found.
    pub(super) fn bind_instances(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Converted<()> {
        self.port_assignments = Vec::new();
        let mut pending = self
            .instantiations
            .iter()
            .copied()
            .map(|id| (id, None))
            .collect::<std::collections::VecDeque<_>>();
        let dependencies = self
            .packages
            .interface_plan
            .interface_dependencies
            .get(&self.name);
        if let Some(dependencies) = dependencies {
            order_connected(pending.make_contiguous(), dependencies, &self.name)?;
        }
        let declarations = Arc::new(
            tree.root_unit()?
                .items
                .iter()
                .filter_map(|&id| generate::callable_name(id, tree.declarations()))
                .chain(
                    self.imported
                        .hierarchical_subroutines
                        .iter()
                        .map(|s| s.name.clone()),
                )
                .chain(
                    self.imported
                        .hierarchical_dpi
                        .iter()
                        .map(|s| s.name().to_owned()),
                )
                .collect::<HashSet<_>>(),
        );
        let root = &tree.root_unit()?.items;
        let generated_calls = !pending.is_empty()
            && native_body_items(tree)?.iter().any(|id| {
                generate::callable_name(*id, tree.declarations()).is_some() && !root.contains(id)
            });
        let mut generated = None;
        loop {
            if pending.is_empty() && generated.is_none() {
                // Interface constants now exist, so dependent ordinary declarations
                // can be collected before elaborating generate conditions and bounds.
                let header_tree = declaration_view(tree)?;
                let header_ports = self.view_ports.clone();
                let mut header_imports = self.imported.clone();
                header_imports.declarations_only = true;
                let caller = Module::from_selected_scope(
                    &tree.child(&header_tree, &self.overrides),
                    session,
                    &self.name,
                    &self.overrides,
                    self.interfaces,
                    Arc::new(header_imports),
                    true,
                    Some(&header_ports),
                )?;
                self.caller_ports = caller.ports.clone();
                self.caller_symbols = caller.symbols.unwrap();
                let mut current = self.caller_symbols.clone();
                current.extend(&self.imported);
                current.local_calls.clone_from(&self.imported.local_calls);
                let tree = &tree.importing(Arc::new(current.clone()));
                let tree = &tree.with_functions(current.constant_functions.clone());
                let items = generate::items_and_parameters(
                    tree,
                    session,
                    &current.const_env,
                    &current.type_aliases,
                    None,
                )?;
                for item in items.items.iter() {
                    if let celox_sv_syntax::BodyItemKind::Instance(native) =
                        tree.declarations().body_item(item.id).kind
                        && self.definitions.contains_key(
                            tree.instantiated_key(tree.declarations().instantiation(native)),
                        )
                    {
                        self.imported.interface_declarations.insert(item.id);
                        pending.push_back((item.id, Some(item.clone())));
                    }
                }
                if pending.is_empty() {
                    break;
                }
                // The signature above contains only the module's declarations.
                // A generated instance also sees variables of the active blocks,
                // including a new binding for every iteration of a loop (27.3).
                let locals = items
                    .items
                    .iter()
                    .filter(|item| !item.scope_name().is_empty());
                self.caller_symbols
                    .signals
                    .extend(declarations::signals_from_items(
                        tree,
                        session,
                        locals,
                        &current.type_aliases,
                        false,
                    )?);
                generated = Some(CallTargets::bind(tree, session, Some(&items))?);
                if let Some(dependencies) = dependencies {
                    order_connected(pending.make_contiguous(), dependencies, &self.name)?;
                }
            }
            let Some((id, generated_item)) = pending.pop_front() else {
                break;
            };
            if generated_item.is_none() {
                // Newly bound instances may unlock declarations used by the next
                // instance's overrides. Keep only still-unbound dependencies out.
                let (header_ports, header_tree) = binding_declaration_view(
                    &self.view_ports,
                    &self.instantiations,
                    self.interface_ports,
                    tree,
                    &self.imported,
                )?;
                let mut header_imports = self.imported.clone();
                header_imports.declarations_only = true;
                let caller = Module::from_selected_scope(
                    &tree.child(&header_tree, &self.overrides),
                    session,
                    &self.name,
                    &self.overrides,
                    self.interfaces,
                    Arc::new(header_imports),
                    true,
                    Some(&header_ports),
                )?;
                self.caller_ports = caller.ports.clone();
                self.caller_symbols = caller.symbols.unwrap();
            }
            let direct;
            let calls = if let Some(calls) = &generated {
                calls
            } else {
                let mut current = self.caller_symbols.clone();
                current.extend(&self.imported);
                let tree = &tree.importing(Arc::new(current.clone()));
                let tree = &tree.with_functions(current.constant_functions.clone());
                // A direct instance can call into a sibling generate block.
                // Its conditions may still need constants from unbound
                // interfaces. bind_instances checks them after this pass.
                let items = if generated_calls {
                    generate::items_and_parameters(
                        tree,
                        session,
                        &current.const_env,
                        &current.type_aliases,
                        None,
                    )
                    .ok()
                } else {
                    None
                };
                direct = CallTargets::bind(tree, session, items.as_ref())?;
                &direct
            };
            self.bind_instance(tree, session, id, generated_item, &declarations, calls)?;
        }
        Ok(())
    }

    /// Binds the instances of one interface instantiation, `generated_item` if a
    /// generate construct elaborated it: their members become symbols the module
    /// imports, and their port connections assignments of the module.
    fn bind_instance(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        id: celox_sv_syntax::BodyItemId,
        mut generated_item: Option<generate::Item>,
        declarations: &Arc<HashSet<String>>,
        calls: &CallTargets,
    ) -> Converted<()> {
        let mut current = self.caller_symbols.clone();
        current.extend(&self.imported);
        if let Some(item) = &generated_item {
            current
                .const_env
                .extend(item.env.iter().map(|(name, value)| (name.clone(), *value)));
        }
        let symbols = Arc::new(current.clone());
        if let Some(item) = &mut generated_item {
            item.refresh_imports(symbols.clone());
        }
        let tree = &tree.importing(symbols);
        let tree = &tree.with_functions(current.constant_functions.clone());
        // Exported scope symbols omit ordinary module ports. Keep the
        // selected caller header available for connection width discovery.
        let mut connection_ports = self.caller_ports.clone();
        connection_ports.extend(current.ports.iter().cloned());
        let mut dimensions = packed_dimensions_from_ports_and_signals(
            &connection_ports,
            &current.signals,
            &current.const_env,
            &current.type_aliases,
        );
        dimensions.extend(parameter_packed_dimensions(&current.parameters));
        dimensions.functions = Arc::new(current.functions.clone());
        dimensions
            .function_return_types
            .extend(current.function_return_types.clone());
        if let Some(item) = &generated_item {
            let mut views = generate::ScopeViews::new(&dimensions);
            dimensions = views.dimensions(item).clone();
        }
        let native = instances::declaration_from_item(id, tree)?;
        let interface_name = tree.instantiated_key(native).to_owned();
        let (definition_tree, definition_path) = &self.definitions[&interface_name];
        let interface =
            module_interface_from_scope(&tree.child(definition_tree, &HashMap::default()))?;
        let callables = subroutine_owners::module_subroutine_names(definition_tree);
        let bindings = instances::parameter_overrides(
            native.parameters.as_deref(),
            tree,
            session,
            Some(&interface),
            &dimensions,
            true,
        )?;
        let mut values = HashMap::default();
        let mut types = Vec::new();
        for binding in bindings {
            if let Some(ty) = binding.bound_type {
                types.push((binding.name, ty));
            } else if let Some(value) = binding.value {
                let value = substitute_typed_parameter_literals(
                    value,
                    &current.const_env,
                    &parameter_types_from_const_env(&current.const_env),
                );
                values.insert(binding.name, value);
            } else if binding.bound_pattern.is_some() {
                return Err(unsupported("interface pattern parameter binding"));
            } else if !definition_tree
                .root_unit()?
                .overridable_parameters()
                .any(|p| p.name.value() == binding.name)
            {
                return Err(AnalyzerError::UnknownInterfaceParameter {
                    interface: interface_name.clone(),
                    name: binding.name,
                });
            }
        }
        // The specialization the parameter values select, which a virtual
        // interface type must name to denote these instances (25.9).
        let arguments = virtual_interfaces::instance_arguments(session, &interface_name, &values)?;
        for (index, authored) in native.instances.iter().enumerate() {
            let handle = instances::normalize_identifier(&authored.name.spelling);
            let mut values = Cow::Borrowed(&values);
            let mut types = Cow::Borrowed(&types);
            let bound_tree;
            let mut inherited = Vec::new();
            let alias = self.plan.and_then(|plan| plan.children.get(&(id, index)));
            let tree = if let Some(alias) = alias {
                let scoped = generated_item
                    .as_ref()
                    .map_or_else(|| Cow::Borrowed(tree), |item| item.scoped(tree));
                let active_scope = scope::imported(&scoped);
                let binding = self.child_binding(
                    alias,
                    authored,
                    Some(&interface),
                    &scoped,
                    session,
                    &current.const_env,
                    generated_item.as_ref(),
                )?;
                for parameter in &binding.parameters {
                    if let Some(ty) = &parameter.bound_type {
                        types.to_mut().push((parameter.name.clone(), ty.clone()));
                    } else if let Some(value) = &parameter.value {
                        values
                            .to_mut()
                            .insert(parameter.name.clone(), value.clone());
                    }
                }
                let mut symbols = active_scope.as_ref().clone();
                inherited = binding.parameters.clone();
                symbols.interface_instances.insert((id, index), binding);
                bound_tree = scoped.importing(Arc::new(symbols));
                &bound_tree
            } else {
                tree
            };
            let elements = instance_elements(
                &handle,
                &authored.dimensions,
                tree,
                session,
                &current.const_env,
                &current.type_aliases,
            )?;
            if !elements.shape.is_empty() {
                let qualified = generated_item
                    .as_ref()
                    .map_or_else(|| handle.clone(), |item| item.instance_name(&handle));
                let absolute = ArrayBinding {
                    elements: elements
                        .elements
                        .iter()
                        .map(|element| {
                            generated_item
                                .as_ref()
                                .map_or_else(|| element.clone(), |item| item.instance_name(element))
                        })
                        .collect(),
                    shape: elements.shape.clone(),
                    ranges: elements.ranges.clone(),
                };
                self.imported.interface_arrays.insert(qualified, absolute);
                if let Some(item) = &generated_item {
                    self.imported
                        .interface_scopes
                        .entry(item.scope_name().to_string())
                        .or_default()
                        .arrays
                        .insert(handle.clone(), elements.clone());
                }
            }
            for (ordinal, local_handle) in elements.elements.iter().enumerate() {
                let handle = generated_item.as_ref().map_or_else(
                    || local_handle.clone(),
                    |item| item.instance_name(local_handle),
                );
                self.imported
                    .interface_types
                    .insert(handle.clone(), interface_name.clone());
                if !inherited.is_empty() {
                    self.imported
                        .interface_port_parameters
                        .insert(handle.clone(), inherited.clone());
                }
                if !arguments.is_empty() {
                    self.imported
                        .interface_arguments
                        .insert(handle.clone(), arguments.clone());
                }
                if let Some(item) = &generated_item
                    && !item.blocks().is_empty()
                {
                    self.imported
                        .interface_blocks
                        .insert(handle.clone(), item.blocks().into());
                }
                self.imported
                    .state_signals
                    .extend(virtual_interfaces::identity_signal(
                        session,
                        &handle,
                        &interface_name,
                        &arguments,
                    ));
                let connections = instances::port_connections(
                    (id, index),
                    authored,
                    tree,
                    session,
                    &dimensions,
                    Some(&interface),
                )?;
                let outward = self
                    .imported
                    .outward_names
                    .get(&handle)
                    .cloned()
                    .unwrap_or_default();
                let parent = Arc::new(CallScope {
                    module: self.name.clone(),
                    root: timescales::is_design_root(tree, &self.name),
                    instance: crate::InterfaceBodyScope {
                        handle: handle.clone(),
                        blocks: generated_item
                            .as_ref()
                            .map_or_else(Vec::new, |item| item.blocks().to_vec()),
                        interface: interface_name.clone(),
                    },
                    declarations: declarations.clone(),
                    signatures: calls.signatures.clone(),
                    generated: calls.generated.clone(),
                    parent: tree.interface_parent.clone(),
                });
                // A port can denote an instance with the same local name
                // as this one in its parent. Keep the owning scope (6.22).
                let instance = timescales::interface_instance(
                    tree.interface_instance
                        .as_deref()
                        .or(session.scope.as_deref()),
                    &handle,
                );
                let mut module = {
                    let tree = &AnalysisContext {
                        interface_parent: Some(parent.clone()),
                        interface_instance: Some(instance.clone()),
                        // The instance's body runs in it, under the scope
                        // that binds it.
                        instance_scope: Some(timescales::interface_instance(
                            tree.instance_scope.as_deref(),
                            &handle,
                        )),
                        ..tree.clone()
                    };
                    interface_ast::analyze(
                        &tree.child(definition_tree, &values),
                        session,
                        definition_path,
                        self.packages,
                        interface_binding::Bindings {
                            values: &values,
                            types: &types,
                            export_symbols: true,
                            plan: self
                                .packages
                                .interface_plan
                                .modules
                                .get(alias.unwrap_or(&interface_name)),
                        },
                        self.interfaces.extra,
                        self.imported.declarations_only,
                        &outward,
                    )
                    .map_err(|error| instance_body_reference(error, &parent))
                }?;
                // The signals the body's outward names denote are this
                // scope's, which declares them: the body holds them as their
                // placeholders, which no member of the body is named.
                let outer = |signal: &Signal| {
                    matches!(
                        virtual_interfaces::VirtualInterfaceSignal::of(&signal.name),
                        Some(virtual_interfaces::VirtualInterfaceSignal::Upward { .. })
                    ) && outward.iter().any(|name| name.name == signal.name)
                };
                module.signals.retain(|signal| !outer(signal));
                if let Some(symbols) = module.symbols.as_mut() {
                    symbols.state_signals.retain(|signal| !outer(signal));
                    symbols.signals.retain(|signal| !outer(signal));
                }
                let port_syntax = SyntaxTree::empty();
                let port_tree = module.constant_context(&port_syntax);
                let port_symbols = module.symbols.as_ref().unwrap();
                let port_dimensions = packed_dimensions_from_ports_and_signals(
                    &module.ports,
                    &module.signals,
                    &port_symbols.const_env,
                    &port_symbols.type_aliases,
                );
                let mut references = HashMap::default();
                for port in &module.ports {
                    // An interface can itself have an interface port (25.3).
                    // Both instances are in this scope, so bind the member
                    // directly to its owner's signal without a second declaration.
                    if port.direction == PortDirection::Ref
                        && module.home_handles().iter().any(|h| {
                            h.port && h.members.iter().any(|(_, signal)| *signal == port.name)
                        })
                    {
                        let Some(Expr::Ident(actual)) = connections
                            .iter()
                            .find(|c| c.formal == port.name)
                            .and_then(|c| c.actual_expr.as_ref())
                        else {
                            return Err(unsupported(format!(
                                "interface member connection `{}`",
                                port.name
                            )));
                        };
                        for name in structure_member_paths(&port.name, &port.r#type) {
                            let target = format!("{actual}{}", &name[port.name.len()..]);
                            references.insert(name, target);
                        }
                        references.insert(port.name.clone(), actual.clone());
                        continue;
                    }
                    // A ref declared in the interface header denotes its
                    // caller's variable throughout the body (23.3.3.2).
                    if port.direction == PortDirection::Ref {
                        let connection = connections.iter().find(|c| c.formal == port.name);
                        let source = if connection.is_some_and(|c| c.actual_expr.is_some()) {
                            let native = tree.declarations();
                            connection_expression(authored, &port.name, Some(&interface))?.map(
                                |id| {
                                    &native
                                        .expression(expression_binding::ungroup(id, native))
                                        .kind
                                },
                            )
                        } else {
                            None
                        };
                        let (actual, storage) = ref_variable(
                            &interface_name,
                            port,
                            connection,
                            source,
                            generated_item.as_ref(),
                            &current.signals,
                            &connection_ports,
                        )?;
                        let formal_type = port_dimensions.get(&port.name).and_then(|shape| {
                            shape.type_id(
                                &mut session.types,
                                &port_tree.functions,
                                &port_dimensions.const_env,
                            )
                        });
                        let actual_type = dimensions.get(actual).and_then(|shape| {
                            shape.type_id(
                                &mut session.types,
                                &tree.functions,
                                &dimensions.const_env,
                            )
                        });
                        let Some((formal, source)) = formal_type.zip(actual_type) else {
                            return Err(unsupported(format!(
                                "type of ref port `{}` of `{interface_name}`",
                                port.name
                            )));
                        };
                        if !session.types.equivalent(formal, source) {
                            return Err(AnalyzerError::InvalidRefArgument {
                                subroutine: interface_name.clone(),
                                argument: port.name.clone(),
                                detail: "the actual must have an equivalent type (IEEE 1800-2023 6.22.2, 23.3.3.2)".into(),
                            });
                        }
                        if !session.types.queue_bounds_match(formal, source) {
                            return Err(unsupported(format!(
                                "ref port `{}` binding queues with different bounds",
                                port.name
                            )));
                        }
                        for name in std::iter::once(port.name.clone())
                            .chain(structure_member_paths(&port.name, &port.r#type))
                        {
                            self.imported
                                .local_aliases
                                .insert(format!("{handle}.{name}"));
                            let target = format!("{storage}{}", &name[port.name.len()..]);
                            references.insert(name, target);
                        }
                        continue;
                    }
                    let signal = Signal {
                        name: port.name.clone(),
                        r#type: port.r#type.clone(),
                        is_net: port.is_net,
                        unresolved_net: port.unresolved_net,
                        net_resolution: port.net_resolution,
                        net_drive: NetDrive::None,
                        net_kind: port.net_kind,
                        is_const: false,
                        package_variable: None,
                        hierarchical: None,
                        shared_process_control: false,
                        clocking_input: port.clocking_input,
                        force_control: None,
                        site: port.site.clone(),
                    };
                    module.symbols.as_mut().unwrap().signals.push(signal);
                    let Some(connection) = connections
                        .iter()
                        .find(|connection| connection.formal == port.name)
                    else {
                        continue;
                    };
                    let actual = if let Some(pattern) = &connection.bound_pattern {
                        if port.direction != PortDirection::Input {
                            return Err(unsupported(
                                "output/inout/ref interface port assignment pattern",
                            ));
                        }
                        let mut pattern = pattern.clone();
                        pattern.resolve_types(&dimensions)?;
                        pattern.map_expressions(&mut |expr| {
                            let mut expr = substitute_expr_constants_with_parameter_literals(
                                tree,
                                session,
                                expr,
                                &dimensions.const_env,
                                &current.parameter_values,
                            );
                            if let Some(item) = &generated_item {
                                item.expr(&mut expr);
                            }
                            expr
                        });
                        let shape = port_dimensions.get(&port.name).ok_or_else(|| {
                            unsupported("interface assignment pattern port shape")
                        })?;
                        pattern.lower(&port_tree, session, shape, &port_dimensions)?
                    } else if let Some(actual) = connection.actual_expr.clone() {
                        actual
                    } else {
                        continue;
                    };
                    // An untyped pattern takes the single formal's context,
                    // so every element of an interface array receives it.
                    let actual = if elements.shape.is_empty() || connection.bound_pattern.is_some()
                    {
                        actual
                    } else {
                        let port_shape = port_dimensions.get(&port.name).unwrap();
                        let port_width = lvalue_expr_type(
                            &port_tree.functions,
                            &LValue::Ident(port.name.clone()),
                            &port_dimensions,
                        )
                        .ok_or_else(|| unsupported("interface array port width"))?
                        .width;
                        let actual_width = expr_static_width(tree, &actual, &dimensions)
                            .ok_or_else(|| unsupported("interface array connection width"))?;
                        let actual_shape = if let Some(root) =
                            connection_expression(authored, &port.name, Some(&interface))?
                        {
                            dimensions::operand_shape(root, tree, session, &dimensions)?
                        } else if let Expr::Ident(name) = &actual {
                            dimensions.get(name).cloned()
                        } else {
                            None
                        };
                        let unpacked_sizes =
                            |shape: &VariableDimensions,
                             functions: &const_functions::ConstantFunctions,
                             env: &ConstEnv| {
                                shape
                                    .unpacked
                                    .iter()
                                    .map(|dimension| {
                                        usize::try_from(eval_ast_const_expr(
                                            functions,
                                            &dimension.width,
                                            env,
                                        )?)
                                        .ok()
                                    })
                                    .collect::<Option<Vec<_>>>()
                            };
                        let actual_shape = actual_shape
                            .as_ref()
                            .map(|shape| {
                                unpacked_sizes(shape, &tree.functions, &dimensions.const_env)
                            })
                            .unwrap_or_else(|| Some(Vec::new()))
                            .ok_or_else(|| unsupported("interface array actual shape"))?;
                        let port_shape = unpacked_sizes(
                            port_shape,
                            &port_tree.functions,
                            &port_dimensions.const_env,
                        )
                        .ok_or_else(|| unsupported("interface array port shape"))?;
                        let (origin, ascending) =
                            connection_slice_origin(&actual, &tree.functions, &dimensions)?;
                        let shape = ConnectionShape {
                            unpacked: actual_shape,
                            width: actual_width,
                            origin,
                            ascending,
                        };
                        distribute_port_connection(
                            actual,
                            &shape,
                            &port_shape,
                            port_width,
                            &elements,
                            ordinal,
                        )?
                    };
                    let bound = format!("{handle}${}", port.name);
                    let assignment = match port.direction {
                        PortDirection::Input => Assignment::new(LValue::Ident(bound), actual),
                        PortDirection::Output => {
                            Assignment::new(connection_lvalue(actual)?, Expr::Ident(bound))
                        }
                        _ => return Err(unsupported("bidirectional interface declaration port")),
                    };
                    self.port_assignments.push(assignment);
                }
                let symbols = module.symbols.as_ref().unwrap();
                // Only an enum declared here depends on this instance (6.22).
                // The symbol table also includes package imports, which keep
                // their declaring type across every port view (26.3).
                if !module.enum_literals().is_empty() {
                    self.enum_instances.insert(handle.clone(), instance);
                }
                let mut names = binding_names(
                    &module,
                    symbols,
                    &handle,
                    &handle,
                    &mut self.imported,
                    references,
                );
                // The placeholders of the scope's objects stay, or name the
                // scope's own signal they alias.
                names.retain(|name, _| !outward.iter().any(|signal| signal.name == *name));
                // The synthesized names of unnamed blocks do not grant
                // access to the interfaces they contain (27.6).
                if generated_item
                    .as_ref()
                    .is_none_or(|item| item.unnamed_scope_len == 0)
                {
                    bind_parameter_paths(&mut self.parameter_paths, &handle, &module, &names);
                }
                if let Some(item) = &generated_item {
                    let scope = self
                        .imported
                        .interface_scopes
                        .entry(item.scope_name().to_string())
                        .or_default();
                    scope
                        .types
                        .insert(local_handle.clone(), interface_name.clone());
                    for (member, bound) in &names {
                        scope
                            .members
                            .insert(format!("{local_handle}.{member}"), bound.clone());
                    }
                }
                names.extend(
                    outward
                        .iter()
                        .filter_map(|signal| Some((signal.name.clone(), signal.aliased.clone()?))),
                );
                names.extend(
                    parent
                        .targets()
                        .map(|name| (parent.key(name), name.clone())),
                );
                let active = scope::imported(tree);
                let forwarded = forwarded_ports(
                    symbols,
                    alias.and_then(|_| active.interface_instances.get(&(id, index))),
                );
                bind_port_calls(
                    &mut self.imported,
                    &mut self.port_calls,
                    generated_item.as_ref(),
                    local_handle,
                    &module,
                    &forwarded,
                    &mut names,
                );
                if !module.instances.is_empty() {
                    bind_programs(&mut module.instances, &handle, &names, symbols, &forwarded);
                    self.imported.interface_programs.extend(module.instances);
                }
                bind_calls(
                    &mut self.imported,
                    generated_item.as_ref(),
                    local_handle,
                    &callables,
                    &module.generated_parameters,
                    &names,
                );
                let mut bound = instance_symbols(symbols, &names);
                // The body of an interface exports the subroutines of its
                // own covergroup types, not those of the interface instances
                // it binds, which the processes of those instances call.
                if tree
                    .root_unit()
                    .is_ok_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface)
                    && uses_instance_covergroups(&bound)
                {
                    return Err(covergroups::nested_instance());
                }
                covergroups::record_outside_names(session, &tree.functions, &bound);
                self.imported.instance_items.extend(
                    bound.locals.iter().map(|local| local.name.clone()).chain(
                        bound
                            .subroutines
                            .iter()
                            .map(|subroutine| subroutine.name.clone()),
                    ),
                );
                // The instance's processes and subroutines run in it, so
                // their reports name its scope (IEEE 1800-2023 20.10), as
                // their `%m` does (21.2.1.5).
                home_sites(&mut bound, &handle);
                self.imported
                    .initial_processes
                    .extend(bound.initial_processes.iter().cloned());
                self.imported
                    .elaboration_messages
                    .extend(module.elaboration_messages);
                self.imported.extend(&bound);
            }
        }
        Ok(())
    }
}

/// The actual of each port element in the binding scope (25.3).
fn forwarded_ports<'a>(
    symbols: &'a scope::ScopeSymbols,
    binding: Option<&'a InstanceBinding>,
) -> HashMap<&'a String, &'a String> {
    let mut forwarded = HashMap::default();
    if let Some(binding) = binding {
        for (formal, actual) in &binding.interface_actuals.scalar {
            forwarded.insert(formal, actual);
        }
        // A port can renumber its elements, including reversing the bounds.
        for (formal, actuals) in &binding.interface_actuals.arrays {
            if let Some(array) = symbols.interface_arrays.get(formal) {
                forwarded.extend(array.elements.iter().zip(actuals));
            }
        }
    }
    forwarded
}

/// Interface behavior is bound into its host. A program is still a separate
/// instance with its own reactive processes and DPI scope (24.3). Its ports
/// can denote local instances or forward the enclosing interface's ports.
fn bind_programs(
    programs: &mut [Instance],
    handle: &str,
    names: &HashMap<String, String>,
    symbols: &scope::ScopeSymbols,
    forwarded: &HashMap<&String, &String>,
) {
    let owner = generate::scope_component(handle);
    let rename = scope::Renamer { names };
    for child in programs {
        EnclosingScope::bind_interface(&mut child.enclosing, names, symbols);
        child.name = format!("{owner}.{}", child.name);
        for port in &mut child.port_connections {
            port.actual = rename.name(&port.actual);
            port.map_expressions(|expr| rename.expr(expr));
        }
        let ports = &mut child.interface_actuals;
        for actual in ports
            .scalar
            .iter_mut()
            .map(|(_, actual)| actual)
            .chain(ports.arrays.iter_mut().flat_map(|(_, elements)| elements))
        {
            if let Some(bound) = forwarded.get(&*actual) {
                actual.clone_from(bound);
            } else {
                *actual = format!("{owner}.{actual}");
            }
        }
    }
}

/// A reference port connects to a variable, with no intermediate signal or
/// continuous assignment. The same variable may be shared by an entire
/// array of instances.
fn ref_variable<'a>(
    interface: &str,
    port: &Port,
    connection: Option<&'a PortConnection>,
    source: Option<&celox_sv_syntax::ExprKind>,
    item: Option<&generate::Item>,
    signals: &[Signal],
    ports: &[Port],
) -> Converted<(&'a str, String)> {
    let invalid = |detail: &str| AnalyzerError::InvalidRefArgument {
        subroutine: interface.to_string(),
        argument: port.name.clone(),
        detail: format!("{detail} (IEEE 1800-2023 23.3.3.2)"),
    };
    use celox_sv_syntax::ExprKind;
    let Some(connection) = connection.filter(|c| c.actual_expr.is_some()) else {
        return Err(invalid("a ref port must be connected to a variable"));
    };
    let name = match (source, &connection.actual_expr) {
        // An implicit named connection denotes a variable of the same name.
        (None | Some(ExprKind::Name(_) | ExprKind::Member { .. }), Some(Expr::Ident(name))) => name,
        // A whole unpacked structure lowers to a concatenation. The
        // connection retains its name, unlike a source concatenation.
        (Some(ExprKind::Name(_)), Some(Expr::Concat(_))) => &connection.actual,
        (Some(ExprKind::Select { .. } | ExprKind::Member { .. }), _) => {
            return Err(unsupported(format!(
                "ref port `{}` of `{interface}` connected to other than a whole variable",
                port.name
            )));
        }
        _ => return Err(invalid("a ref port requires a variable")),
    };
    // Dimensions use lexical names. Storage uses the elaborated name.
    let storage = item.map_or_else(|| name.clone(), |item| item.name(name));
    let (net, constant) = signals
        .iter()
        .find(|s| s.name == storage)
        .map(|s| (s.is_net, s.is_const))
        .or_else(|| {
            ports
                .iter()
                .find(|p| p.name == storage)
                .map(|p| (p.is_net, p.is_const))
        })
        .ok_or_else(|| invalid("a ref port requires a variable"))?;
    if net {
        return Err(invalid("a net cannot be connected to a ref port"));
    }
    if port.is_const {
        return Err(unsupported("const ref interface declaration port"));
    }
    if constant {
        return Err(invalid(
            "a constant cannot be connected to a non-const ref port",
        ));
    }
    Ok((name, storage))
}

/// An interface's callable names are visible to a hierarchical caller
/// even though its behavior is bound into the surrounding module (25.3).
/// Keep the path components separate, including escaped identifiers (5.6.1).
fn bind_calls(
    imported: &mut scope::ScopeSymbols,
    item: Option<&generate::Item>,
    handle: &str,
    declared: &[String],
    nested: &crate::ir::GenerateScopes,
    names: &HashMap<String, String>,
) {
    if declared.is_empty() && nested.subroutines.is_empty() {
        return;
    }
    let mut path = item.map_or_else(Vec::new, |item| item.blocks().to_vec());
    path.push(generate::scope_component(handle));
    let prefix: usize = path.iter().map(|part| part.len() + 1).sum();
    let mut publish = |suffix: &[String], name: &str, hidden: usize| {
        if let Some(bound) = names.get(name) {
            let mut full = path.clone();
            full.extend_from_slice(suffix);
            // An unnamed generate block can be entered only from within.
            // Its prefix is relative to the host after binding (27.6).
            let private = if hidden == 0 {
                item.map_or(0, |item| item.unnamed_scope_len)
            } else {
                prefix + hidden
            };
            imported
                .interface_calls
                .insert(full, (bound.clone(), private));
        }
    };
    for name in declared {
        publish(std::slice::from_ref(name), name, 0);
    }
    for (suffix, (name, hidden)) in &nested.subroutines {
        publish(suffix, name, *hidden);
    }
}

fn bind_port_calls(
    imported: &mut scope::ScopeSymbols,
    port_calls: &mut HashMap<Vec<String>, (String, usize)>,
    item: Option<&generate::Item>,
    handle: &str,
    module: &Module,
    forwarded: &HashMap<&String, &String>,
    names: &mut HashMap<String, String>,
) {
    let nested = &module.generated_parameters;
    if nested.port_calls.is_empty() {
        return;
    }
    let mut path = item.map_or_else(Vec::new, |item| item.blocks().to_vec());
    path.push(generate::scope_component(handle));
    // Interface ports disappear when the instance is bound into this
    // scope. A call through such a port either reaches its owner here or
    // continues through a port of this scope.
    let prefix: usize = path.iter().map(|part| part.len() + 1).sum();
    for (suffix, (formal, hidden)) in &nested.port_calls {
        let private = if *hidden == 0 {
            item.map_or(0, |item| item.unnamed_scope_len)
        } else {
            prefix + hidden
        };
        let Some(&actual) = forwarded.get(formal) else {
            continue;
        };
        let mut full = path.clone();
        full.extend_from_slice(suffix);
        let name = suffix.last().unwrap();
        // Processes of this interface may call the port directly.
        // Its symbols do not export the port's copy of a subroutine.
        // Redirect those calls to the owner's body as well (25.3).
        if let Some(local) = module
            .symbols
            .as_ref()
            .unwrap()
            .interface_members
            .get(&format!("{formal}.{name}"))
            && let Some(target) = imported.interface_members.get(&format!("{actual}.{name}"))
        {
            names.insert(local.clone(), target.clone());
        }
        if imported.interface_port_handles.contains(actual) {
            imported.interface_members.remove(&full.join("."));
            if port_calls.contains_key(&[generate::scope_component(actual), name.clone()][..]) {
                port_calls.insert(full, (actual.clone(), private));
            }
        } else if let Some(bound) = imported
            .interface_members
            .get(&format!("{actual}.{name}"))
            .cloned()
        {
            imported
                .interface_members
                .insert(full.join("."), bound.clone());
            imported.interface_calls.insert(full, (bound, private));
        }
    }
}

/// Whether the processes or the other subroutines of `symbols`, those of an
/// interface instance, call a subroutine of a covergroup type of the
/// interface (see `covergroups::instance_subroutine`).
fn uses_instance_covergroups(symbols: &crate::ast::scope::ScopeSymbols) -> bool {
    if !symbols
        .subroutines
        .iter()
        .any(|subroutine| covergroups::is_instance_subroutine(&subroutine.name))
    {
        return false;
    }
    let mut calls = Vec::new();
    for process in &symbols.initial_processes {
        module_elaboration::stmt_calls(&process.body, &mut calls);
    }
    for process in &symbols.ff_processes {
        module_elaboration::stmt_calls(&process.body, &mut calls);
    }
    for process in &symbols.comb_processes {
        module_elaboration::stmt_calls(&process.body, &mut calls);
    }
    for subroutine in &symbols.subroutines {
        if !covergroups::is_instance_subroutine(&subroutine.name) {
            module_elaboration::subroutine_calls(subroutine, &mut calls);
        }
    }
    calls.into_iter().any(covergroups::is_instance_subroutine)
}

/// Mark the sites of `symbols`, the processes and subroutines of interface
/// instance `handle`, as sites of that instance (see
/// [`celox_design::SiteHome`]): the scope of the module instance that holds
/// it, then `handle`, which `%m` names in them with the blocks and
/// subroutines under it. A site of an interface instance in this one names
/// that instance under `handle`; one with another home keeps it. A call
/// through a virtual interface runs a copy of a subroutine of the
/// interface's definition, which names its instance itself.
fn home_sites(symbols: &mut crate::ast::scope::ScopeSymbols, handle: &str) {
    let mark = |stmts: &mut [Stmt]| {
        crate::procedural::visit_site_homes(stmts, &mut |home| match home {
            None => {
                *home = Some(celox_design::SiteHome::Path {
                    up: Some(0),
                    down: Vec::new(),
                    within: Some(handle.to_string()),
                });
            }
            Some(celox_design::SiteHome::Path {
                up: Some(0),
                down,
                within: Some(within),
            }) if down.is_empty() => {
                *within = format!("{handle}.{within}");
            }
            Some(_) => {}
        });
    };
    for process in &mut symbols.initial_processes {
        mark(&mut process.body);
        mark(&mut process.validation_body);
    }
    for process in &mut symbols.comb_processes {
        mark(&mut process.body);
        mark(&mut process.sensitivity_body);
    }
    for process in &mut symbols.ff_processes {
        mark(&mut process.body);
    }
    for subroutine in &mut symbols.subroutines {
        let subroutine = Arc::make_mut(subroutine);
        mark(&mut subroutine.body);
        mark(&mut subroutine.sensitivity_body);
    }
}

/// A deferred call already names the interface in the module where
/// lookup continues. A signal needs an outward binding on the immediate
/// instance, which is not supported across nested interfaces.
fn instance_body_reference(error: AnalyzerError, scope: &CallScope) -> AnalyzerError {
    match error {
        AnalyzerError::HierarchicalReference {
            path,
            components,
            interface: None,
        } => {
            if let Some(parent) = &scope.parent {
                return unsupported(format!(
                    "hierarchical name `{path}` in the body of an interface instance nested in interface instance `{}`",
                    parent.instance.handle
                ));
            }
            AnalyzerError::HierarchicalReference {
                path,
                components,
                interface: Some(Box::new(scope.instance.clone())),
            }
        }
        AnalyzerError::WithWarnings { error, warnings } => AnalyzerError::WithWarnings {
            error: Box::new(instance_body_reference(*error, scope)),
            warnings,
        },
        AnalyzerError::WithLocation { error, location } => AnalyzerError::WithLocation {
            error: Box::new(instance_body_reference(*error, scope)),
            location,
        },
        error => error,
    }
}

/// Bind local actuals before their consumers. Elaborated loop iterations of the
/// same declaration retain their generate order.
fn order_connected(
    items: &mut [(celox_sv_syntax::BodyItemId, Option<generate::Item>)],
    dependencies: &HashMap<celox_sv_syntax::BodyItemId, HashSet<celox_sv_syntax::BodyItemId>>,
    owner: &str,
) -> Converted<()> {
    let mut ids = Vec::new();
    let mut indices = HashMap::default();
    for (id, _) in items.iter() {
        indices.entry(*id).or_insert_with(|| {
            ids.push(*id);
            ids.len() - 1
        });
    }
    let mut order = generate::DependencyOrder::from_indices(ids.iter().map(|id| {
        dependencies
            .get(id)
            .into_iter()
            .flatten()
            .filter_map(|actual| indices.get(actual).copied())
    }));
    let mut ranks = vec![0; ids.len()];
    for rank in 0..ids.len() {
        let index = order.pop_ready().ok_or_else(|| {
            unsupported(format!("cyclic interface port connections in `{owner}`"))
        })?;
        ranks[index] = rank;
        order.complete(index);
    }
    items.sort_by_key(|(id, _)| ranks[indices[id]]);
    Ok(())
}

/// The root prototypes are already bound by the declaration pass. Add
/// generated prototypes once per elaborated scope, without exporting
/// them to the interface as local declarations.
struct CallTargets {
    signatures: Arc<scope::ScopeSymbols>,
    generated: Option<crate::ir::GeneratedParameterLiterals>,
}

impl CallTargets {
    fn bind(
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        items: Option<&generate::ElaboratedItems>,
    ) -> Converted<Self> {
        let mut signatures = tree.imported.clone();
        if let Some(items) = items
            && !items.parameters.subroutines.is_empty()
        {
            let scope = &tree.imported;
            let aliases = scope.type_aliases.clone().into();
            let (names, shapes, directions) =
                procedural::subroutine_argument_names(tree, session, &scope.const_env, &aliases)?;
            let results = procedural::function_returns(tree, session, &aliases, &scope.const_env)?;
            let mut dimensions =
                PackedDimensions::new(HashMap::default(), &scope.const_env, &scope.type_aliases);
            dimensions.constant_types = scope.constant_types.clone().into_iter().collect();
            let imports = dpi::imports(&items.items, tree, session, &dimensions)?;
            let signatures = Arc::make_mut(&mut signatures);
            // The declaration view used to bind the caller's header
            // omits generate constructs. Collect results in their own
            // parameter and type environments, like the formals.
            for (name, result) in results {
                signatures
                    .function_return_types
                    .entry(name)
                    .or_insert(result);
            }
            signatures
                .function_return_types
                .extend(imports.iter().filter_map(|import| {
                    FunctionReturnMetadata::from_dpi(import, session)
                        .map(|result| (import.name().to_owned(), result))
                }));
            signatures.subroutine_params.extend(names);
            signatures.subroutine_shapes.extend(
                shapes
                    .into_iter()
                    .map(|(name, shape)| (name, Arc::new(shape))),
            );
            let dirs = Arc::make_mut(&mut signatures.subroutine_directions);
            dirs.extend(directions);
            dpi::bind_signatures(
                &imports,
                session,
                &mut signatures.subroutine_params,
                &mut signatures.subroutine_shapes,
                dirs,
            );
        }
        Ok(Self {
            signatures,
            generated: items.map(|items| items.parameters.clone()),
        })
    }
}
