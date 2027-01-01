//! Interface ports of child instances, and the module the bindings give.

use super::*;

impl ModuleBinding<'_> {
    /// Binds the interface ports of the child instances the plan of the module
    /// names, to the interface instances the module connects to them.
    pub(super) fn bind_children(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Converted<()> {
        if let Some(plan) = self.plan.filter(|plan| !plan.children.is_empty()) {
            let mut current = self.caller_symbols.clone();
            current.extend(&self.imported);
            let tree = &tree.importing(Arc::new(current.clone()));
            let tree = &tree.with_functions(current.constant_functions.clone());
            for item in
                generate::items(tree, session, &current.const_env, &current.type_aliases)?.iter()
            {
                let tree = &item.scoped(tree);
                let celox_sv_syntax::BodyItemKind::Instance(native) =
                    tree.declarations().body_item(item.id).kind
                else {
                    continue;
                };
                let native = tree.declarations().instantiation(native);
                let original = tree.instantiated_key(native);
                if self.definitions.contains_key(original) {
                    continue;
                }
                for (index, authored) in native.instances.iter().enumerate() {
                    let Some(alias) = plan.children.get(&(item.id, index)) else {
                        continue;
                    };
                    let binding = self.child_binding(
                        alias,
                        authored,
                        self.interfaces.get(original),
                        tree,
                        session,
                        &item.env,
                        Some(item),
                    )?;
                    if item.scope_name().is_empty() {
                        self.imported
                            .interface_instances
                            .insert((item.id, index), binding);
                    } else {
                        self.imported
                            .interface_scopes
                            .entry(item.scope_name().to_string())
                            .or_default()
                            .instances
                            .insert((item.id, index), binding);
                    }
                }
            }
        }
        Ok(())
    }

    /// The module, analyzed with the symbols its interfaces were bound to.
    pub(super) fn finish(
        mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Converted<Option<Module>> {
        for assignment in self.port_assignments {
            self.imported.comb_processes.push(CombProcess::new(
                CombProcessKind::ContinuousAssign,
                None,
                vec![assignment],
            ));
        }
        // Check authored declarations before module collection can prefer a local
        // function/type/constant over an imported interface binding of the same name.
        let authored = imports::scope_names(tree)?;
        for (path, bound) in &self.imported.interface_members {
            if authored.contains(bound) && !self.imported.local_aliases.contains(path) {
                return Err(unsupported(format!(
                    "interface binding collides with declaration `{bound}`"
                )));
            }
        }
        let mut module = Module::from_selected_scope(
            tree,
            session,
            &self.name,
            &self.overrides,
            self.interfaces,
            Arc::new(self.imported),
            self.bindings.export_symbols,
            Some(&self.view_ports),
        )?;
        if !self.parameter_paths.is_empty() {
            Arc::make_mut(&mut module.generated_parameters).interface_parameters =
                self.parameter_paths;
        }
        if !self.port_calls.is_empty() {
            Arc::make_mut(&mut module.generated_parameters).port_calls = self.port_calls;
        }
        let mut names = HashSet::default();
        for name in module
            .ports
            .iter()
            .map(|port| &port.name)
            .chain(module.signals.iter().map(|signal| &signal.name))
        {
            if !names.insert(name) {
                return Err(unsupported(format!(
                    "interface binding collides with declaration `{name}`"
                )));
            }
        }
        Ok(Some(module))
    }

    pub(super) fn child_binding(
        &self,
        alias: &str,
        authored: &celox_sv_syntax::InstanceDeclarator,
        header: Option<&ModuleInterface>,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        env: &ConstEnv,
        item: Option<&generate::Item>,
    ) -> Converted<InstanceBinding> {
        let child = &self.packages.interface_plan.modules[alias];
        let original = &child.original;
        let active_scope = scope::imported(tree);
        let mut connections = HashMap::default();
        let mut parameters = Vec::new();
        let mut interface_actuals = crate::ir::InterfaceActuals::default();
        for port in &child.ports {
            let actual = connection_expression(authored, &port.name, header)?;
            let actuals = connection_array(actual, &port.name, tree, session, env, &active_scope)?;
            if actuals.shape.len() != port.array_rank {
                return Err(unsupported(format!(
                    "interface array rank mismatch at `{original}.{}`",
                    port.name
                )));
            }
            let mut members = Vec::new();
            for (ordinal, handle) in actuals.elements.iter().enumerate() {
                let prefix = if port.array_rank == 0 {
                    port.name.clone()
                } else {
                    format!("{}${ordinal}", port.name)
                };
                // The declaring instance participates in the specialization
                // just like the port's array shape. Match elements by ordinal,
                // including through a port with different bounds (25.3).
                if !self.enum_instances.is_empty() {
                    let qualified = item.and_then(|item| item.interface_handle(handle));
                    if let Some(instance) = self
                        .enum_instances
                        .get(qualified.as_ref().unwrap_or(handle))
                    {
                        parameters.push(ParameterOverride::new(
                            format!("{}$$enum{ordinal}", port.name),
                            Some(ConstExpr::Literal(format!("{instance:?}"))),
                        ));
                    }
                }
                let targets = port_references(port, &active_scope, Some(handle));
                for (member, _) in port.members.iter().chain(&targets) {
                    let actual = active_scope
                        .interface_members
                        .get(&format!("{handle}.{member}"))
                        .ok_or_else(|| {
                            unsupported(format!("unbound interface member `{handle}.{member}`"))
                        })?
                        .clone();
                    members.push(PortConnection::new(
                        format!("{prefix}${member}"),
                        actual.clone(),
                        Some(Expr::Ident(actual)),
                    ));
                }
            }
            connections.insert(port.name.clone(), members);
            // The actual by the module's name for it, resolved
            // through the generate scopes around the instance as
            // the connection is.
            let qualified = |element: &String| match item {
                Some(item) => item.interface_handle(element),
                None => active_scope
                    .interface_types
                    .contains_key(element)
                    .then(|| element.clone()),
            };
            if port.array_rank == 0 {
                if let Some(actual) = qualified(&actuals.elements[0]) {
                    interface_actuals.scalar.push((port.name.clone(), actual));
                }
            } else if let Some(elements) = actuals
                .elements
                .iter()
                .map(qualified)
                .collect::<Option<Vec<_>>>()
            {
                interface_actuals.arrays.push((port.name.clone(), elements));
            }
            for (dimension, size) in actuals.shape.iter().enumerate() {
                parameters.push(ParameterOverride::new(
                    format!("{}$$dimension{dimension}", port.name),
                    Some(ConstExpr::Literal(size.to_string())),
                ));
            }
            let handle = &actuals.elements[0];
            let qualified = qualified(handle);
            if let Some(inherited) = active_scope
                .interface_port_parameters
                .get(qualified.as_ref().unwrap_or(handle))
            {
                parameters.extend(inherited.iter().cloned().map(|mut parameter| {
                    parameter.name = format!("{}${}", port.name, parameter.name);
                    parameter
                }));
            }
            for parameter in &port.type_parameters {
                let bound = active_scope
                    .interface_members
                    .get(&format!("{handle}.{parameter}"))
                    .ok_or_else(|| {
                        unsupported(format!(
                            "unbound interface type parameter `{handle}.{parameter}`"
                        ))
                    })?;
                let ty = active_scope.type_aliases.get(bound).ok_or_else(|| {
                    unsupported(format!("interface type parameter `{handle}.{parameter}`"))
                })?;
                parameters.push(ParameterOverride::type_override(
                    format!("{}${parameter}", port.name),
                    ty.clone(),
                ));
            }
            for parameter in &port.parameters {
                let bound = active_scope
                    .interface_members
                    .get(&format!("{handle}.{parameter}"))
                    .ok_or_else(|| {
                        unsupported(format!(
                            "unbound interface parameter `{handle}.{parameter}`"
                        ))
                    })?;
                let value = active_scope
                    .parameter_values
                    .get(bound)
                    .cloned()
                    .and_then(|expr| expr_to_const(session, expr))
                    .ok_or_else(|| {
                        unsupported(format!("interface parameter `{handle}.{parameter}`"))
                    })?;
                parameters.push(ParameterOverride::new(
                    format!("{}${parameter}", port.name),
                    Some(value),
                ));
            }
        }
        Ok(InstanceBinding {
            module: alias.to_owned(),
            connections,
            parameters,
            interface_actuals,
        })
    }
}
