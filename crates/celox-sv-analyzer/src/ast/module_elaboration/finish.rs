//! The symbols a scope exports and the module it elaborates to.

use super::*;

impl ScopeElaboration<'_> {
    // A package or interface consumer also binds the processes of the
    // scope. A foreign class specialization takes the caller's declarations
    // and methods. Its caller already owns the only copy of its processes
    // needed for execution (see `classes::foreign::hand_over`).
    fn exported_processes<T: Clone>(&self, processes: &[T]) -> Vec<T> {
        if self.exports == Exports::All {
            processes.to_vec()
        } else {
            Vec::new()
        }
    }

    /// The symbols of a package, or of a scope that exports them, for the scopes
    /// that use it.
    pub(super) fn symbols(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        inline_randomizations: Vec<classes::constraints::InlineRequest>,
    ) -> Option<scope::ScopeSymbols> {
        // A package parameter whose value calls a constant function with an
        // array parameter of the package is published with the literal of
        // that array as the argument (IEEE 1800-2023 13.4.3): a scope that
        // uses the parameter has the package's constants, not its arrays'
        // elements. A package has no overrides, so the value is fixed.
        if self.is_package {
            for parameter in &mut self.parameters {
                parameter.value = parameter.value.take().map(|value| {
                    parameters::substitute_array_parameter_arguments(value, &self.const_env)
                });
            }
        }
        if self.exports != Exports::None {
            self.packed_dimensions.constant_types.extend(
                classes::specializations::export_constant_types(syntax_tree, session),
            );
        }
        // A package keeps its symbols for the scopes that use it.
        (self.exports != Exports::None).then(|| scope::ScopeSymbols {
            unit: None,
            package_scopes: self.imported.package_scopes.clone(),
            design_subroutines: self.imported.design_subroutines.clone(),
            classes: classes::scope_classes(syntax_tree, session, &self.const_env)
                .into_iter()
                .map(Arc::new)
                .collect(),
            // A scope that binds an instance of the interface lowers its
            // code, which handles objects of the classes the interface sees
            // (IEEE 1800-2023 25.3): a package's importers see those
            // themselves.
            object_classes: if self.is_package {
                Vec::new()
            } else {
                self.imported
                    .classes
                    .iter()
                    .chain(&self.imported.object_classes)
                    .cloned()
                    .collect()
            },
            class_member_types: classes::specializations::export_member_types(syntax_tree, session),
            covergroups: {
                let mut models: Vec<_> = session.covergroups.values().cloned().collect();
                models.sort_by(|left, right| left.name.cmp(&right.name));
                models
            },
            inline_randomizations,
            // A scope exports no other instance's subroutines.
            hierarchical_subroutines: Vec::new(),
            local_calls: HashMap::default(),
            hierarchical_dpi: Vec::new(),
            declarations_only: self.imported.declarations_only,
            type_parameter_bindings: HashMap::default(),
            pattern_parameter_bindings: HashMap::default(),
            const_env: (*self.const_env).clone(),
            parameter_values: self.parameter_values.clone(),
            parameters: self.parameters.clone(),
            // A class of the scope is a type of it (IEEE 1800-2023 8.3).
            type_aliases: self
                .type_aliases
                .iter()
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .chain(classes::scope_class_types(syntax_tree, &mut session.types))
                .collect(),
            // The types the scope declares, also those that have no
            // binding, for its importers (IEEE 1800-2023 26.3). Those it
            // imports are the exporting packages' own, which an import
            // or export makes visible by name.
            type_declarations: types::declared_type_names(syntax_tree).unwrap_or_default(),
            enum_constants: self.enum_constants.clone(),
            constant_types: self
                .packed_dimensions
                .constant_types
                .iter()
                .map(|(name, r#type)| (name.clone(), r#type.clone()))
                .collect(),
            functions: self.functions.clone(),
            function_return_types: (*self.packed_dimensions.function_return_types).clone(),
            constant_functions: syntax_tree.functions.clone(),
            subroutine_params: self.subroutine_params.clone(),
            subroutine_shapes: self.subroutine_shapes.clone(),
            subroutine_directions: self.signature_directions.clone(),
            subroutines: self.exported_subroutines(),
            locals: self.exported_locals(),
            // The host of an interface instance executes its initializers
            // and methods, including calls to package DPI functions.
            dpi_imports: self
                .dpi_imports
                .iter()
                .chain(
                    self.imported
                        .dpi_imports
                        .iter()
                        .filter(|_| !self.is_package),
                )
                .cloned()
                .collect(),
            // A package's signals are its array parameters and constant
            // variables, initialized by its initial processes.
            signals: self.signals.clone(),
            ports: Vec::new(),
            state_signals: Vec::new(),
            initial_processes: self.exported_processes(&self.initial_processes),
            comb_processes: self.exported_processes(&self.comb_processes),
            ff_processes: self.exported_processes(&self.ff_processes),
            aliases: self.imported.aliases.clone(),
            interface_members: self.imported.interface_members.clone(),
            clocking_outputs: self.imported.clocking_outputs.clone(),
            // A scope exports no other instance's parameters either.
            hierarchical_constants: HashMap::default(),
            outward_names: self.imported.outward_names.clone(),
            local_aliases: self.imported.local_aliases.clone(),
            instance_aliases: self.imported.instance_aliases.clone(),
            external_forces: Vec::new(),
            interface_types: self.imported.interface_types.clone(),
            interface_port_parameters: self.imported.interface_port_parameters.clone(),
            interface_port_handles: self.imported.interface_port_handles.clone(),
            interface_modports: self.imported.interface_modports.clone(),
            interface_arguments: self.imported.interface_arguments.clone(),
            interface_blocks: self.imported.interface_blocks.clone(),
            interface_arrays: self.imported.interface_arrays.clone(),
            interface_scopes: self.imported.interface_scopes.clone(),
            interface_declarations: self.imported.interface_declarations.clone(),
            // A scope that binds an instance of this one names the items of
            // the instances in it by the names it binds (see
            // `interface_binding`).
            instance_items: HashSet::default(),
            interface_programs: Vec::new(),
            interface_calls: HashMap::default(),
            interface_instances: self.imported.interface_instances.clone(),
            generate_imports: HashMap::default(),
            // The imports of the scope's blocks bind there only.
            block_imports: HashMap::default(),
            block_calls: HashMap::default(),
            elaboration_messages: if self.exports == Exports::All {
                self.imported
                    .elaboration_messages
                    .iter()
                    .cloned()
                    .chain(self.elaboration_messages.iter().cloned())
                    .collect()
            } else {
                Vec::new()
            },
        })
    }

    /// The variables of the scope for the scopes that use its symbols: its
    /// own, and those of the interface instances it binds (see
    /// `interface_binding`), which are its state as their signals and
    /// processes are, though [`Self::lower_imported`] declares them only
    /// for its own module. A scope that binds an instance of this one, an
    /// interface, then declares them for it too (IEEE 1800-2023 25.3).
    fn exported_locals(&self) -> Vec<Arc<LocalVariable>> {
        let mut known = self
            .locals
            .iter()
            .map(|local| local.name.as_str())
            .collect::<HashSet<_>>();
        self.locals
            .iter()
            .cloned()
            .map(Arc::new)
            .chain(
                self.imported
                    .locals
                    .iter()
                    .filter(|local| {
                        self.imported.instance_items.contains(&local.name)
                            && known.insert(&local.name)
                    })
                    .cloned(),
            )
            .collect()
    }

    /// The subroutines of the scope for the scopes that use its symbols:
    /// its own, and those of the interface instances it binds, as
    /// [`Self::exported_locals`].
    fn exported_subroutines(&self) -> Vec<Arc<Subroutine>> {
        let mut known = self
            .subroutines
            .iter()
            .map(|subroutine| subroutine.name.as_str())
            .collect::<HashSet<_>>();
        self.subroutines
            .iter()
            .cloned()
            .map(Arc::new)
            .chain(
                self.imported
                    .subroutines
                    .iter()
                    .filter(|subroutine| {
                        self.imported.instance_items.contains(&subroutine.name)
                            && known.insert(&subroutine.name)
                    })
                    .cloned(),
            )
            .collect()
    }

    /// Drops the subroutines of the covergroup types that the scope's own
    /// code does not reach, with their locals. A package and a compilation
    /// unit make the subroutines of every covergroup they declare (IEEE
    /// 1800-2023 19.3) for the scopes that use the types, which take them
    /// from the symbols the scope exports. The module of the scope itself
    /// holds the state of its variables and needs those its own code calls:
    /// the handles among the locals of the others would be state of every
    /// design that uses a variable of the package, also of one that
    /// constructs no covergroup.
    pub(super) fn drop_unreached_covergroup_subroutines(&mut self) {
        if self.exports == Exports::None
            || !self
                .subroutines
                .iter()
                .any(|subroutine| covergroups::is_class(&subroutine.name))
        {
            return;
        }
        let reached = self.reached_covergroup_subroutines();
        let mut dropped = HashSet::default();
        self.subroutines.retain(|subroutine| {
            let keep = !covergroups::is_class(&subroutine.name)
                || reached.contains(subroutine.name.as_str());
            if !keep {
                dropped.extend(subroutine_locals(subroutine));
            }
            keep
        });
        self.locals.retain(|local| !dropped.contains(&local.name));
    }

    /// Adds the subroutines, locals and DPI imports of the packages the scope
    /// uses. Returns the package parameters it sees.
    pub(super) fn lower_imported(&mut self) -> Converted<Vec<Parameter>> {
        // The subroutines of the packages the module uses that it can call,
        // and their locals and DPI imports, are lowered with it.
        {
            let mut known: HashSet<&str> = self
                .subroutines
                .iter()
                .map(|subroutine| subroutine.name.as_str())
                .collect();
            let mut imported: HashMap<&str, &Subroutine> = HashMap::default();
            for subroutine in &self.imported.subroutines {
                if !known.contains(subroutine.name.as_str()) {
                    imported
                        .entry(subroutine.name.as_str())
                        .or_insert(subroutine);
                }
            }
            // The subroutines of packages the scope does not import, which
            // a specialization it has may call (see
            // `Packages::build_design_subroutines`).
            let design = self.imported.design_subroutines.0.clone();
            let reachable = self.reachable_imports(&imported, design.as_deref(), &known)?;
            // The locals of the imported subroutines come with the scope
            // whether it calls them or not, but those of the subroutines
            // of the covergroup types it does not reach: a package makes
            // them for every covergroup it declares (IEEE 1800-2023 19.3),
            // and the handles among them would be state of every scope
            // that imports the package, also one that uses no covergroup.
            let unreached_locals: HashSet<String> = self
                .imported
                .subroutines
                .iter()
                .filter(|subroutine| {
                    covergroups::is_class(&subroutine.name)
                        && !reachable.contains(subroutine.name.as_str())
                        && !known.contains(subroutine.name.as_str())
                })
                .flat_map(|subroutine| subroutine_locals(subroutine))
                .collect();
            let mut missing = self
                .imported
                .subroutines
                .iter()
                .filter(|subroutine| {
                    reachable.contains(subroutine.name.as_str())
                        && known.insert(subroutine.name.as_str())
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut foreign_locals = Vec::new();
            if let Some(design) = &design {
                let mut names: Vec<_> = reachable
                    .iter()
                    .filter(|name| known.insert(name))
                    .copied()
                    .collect();
                names.sort_unstable();
                // What the reached subroutines name of their packages, which
                // the scope does not import: the packages' variables and
                // DPI imports, as an importing scope declares them.
                let mut named = HashSet::default();
                for name in names {
                    missing.push(design.subroutines[name].clone());
                }
                // So do the other package subroutines the scope has: its own
                // copies, such as a dispatcher it completed (see
                // `Self::complete_dispatchers`), and those it imports from
                // an interface whose instance it binds, which declares their
                // locals as names of its own (IEEE 1800-2023 25.3).
                for subroutine in self
                    .subroutines
                    .iter()
                    .chain(missing.iter().map(|subroutine| &**subroutine))
                {
                    // A method handed over by a type argument can name state
                    // and DPI functions in a package the template did not import.
                    subroutine_names(subroutine, &mut named);
                    foreign_locals.extend(subroutine_locals(subroutine));
                }
                foreign_locals.retain(|local| design.locals.contains_key(local));
                let mut named: Vec<String> = named.into_iter().collect();
                named.sort_unstable();
                for name in &named {
                    if let Some(signal) = design.state_signals.get(name)
                        && !self.signals.iter().any(|known| known.name == *name)
                    {
                        self.signals.push(signal.clone());
                    }
                    if let Some(import) = design.dpi_imports.get(name)
                        && !self
                            .dpi_imports
                            .iter()
                            .any(|known| known.name() == import.name())
                    {
                        self.dpi_imports.push(import.clone());
                    }
                }
            }
            // Shared with the scopes they come from: the scope does not
            // change them.
            self.imported_subroutines.extend(missing);
            let mut known: HashSet<&str> = self
                .locals
                .iter()
                .map(|local| local.name.as_str())
                .collect();
            let mut missing = self
                .imported
                .locals
                .iter()
                .filter(|local| {
                    !unreached_locals.contains(&local.name) && known.insert(local.name.as_str())
                })
                .cloned()
                .collect::<Vec<_>>();
            if let Some(design) = &design {
                for name in &foreign_locals {
                    if known.insert(name.as_str()) {
                        missing.push(Arc::clone(&design.locals[name]));
                    }
                }
            }
            self.imported_locals.extend(missing);
        }
        for import in &self.imported.dpi_imports {
            if !self
                .dpi_imports
                .iter()
                .any(|known| known.name() == import.name())
            {
                self.dpi_imports.push(import.clone());
            }
        }
        let mut imported_parameters = self.imported.parameters.clone();
        imported_parameters.retain(|parameter| {
            !self
                .parameters
                .iter()
                .any(|local| local.name == parameter.name)
        });
        Ok(imported_parameters)
    }

    /// Drops the bodies of the functions that declaration contracts cannot
    /// publish as one expression.
    pub(super) fn prune_symbolic_functions(&mut self, syntax_tree: &AnalysisContext<'_>) {
        // Expression construction tracks only whole-variable assignments.
        // Leave calls of functions with selected/concatenated writes symbolic
        // in declaration contracts rather than publishing a partial body.
        // Expression inlining also sizes formal and return conversions at the
        // default specialization; symbolic signature widths cannot be inlined.
        for subroutine in &self.declaration_subroutines {
            let mut selected_write = false;
            for statement in &subroutine.body {
                statement.walk(&mut |statement| {
                    selected_write |= matches!(
                        statement,
                        crate::procedural::StmtBase::Assign {
                            lhs: crate::ir::LValue::Select { .. },
                            ..
                        } | crate::procedural::StmtBase::AssignConcat { .. }
                    );
                });
            }
            let symbolic_type = subroutine
                .return_type
                .as_ref()
                .is_some_and(|ty| ty.has_symbolic_ranges(&syntax_tree.functions))
                || subroutine
                    .params
                    .iter()
                    .any(|param| param.r#type.has_symbolic_ranges(&syntax_tree.functions));
            if (selected_write || symbolic_type)
                && let Some(function) = self.functions.get_mut(&subroutine.name)
            {
                function.body = None;
            }
        }

        // A native default value is not evidence of a representable symbolic
        // body. Keep failed declaration lowerings visible to contract checking.
        for function in self.functions.values_mut() {
            if !self
                .declaration_subroutines
                .iter()
                .any(|subroutine| subroutine.name == function.name)
            {
                function.body = None;
            }
        }
    }

    /// A port actual that calls a subroutine, such as OpenTitan's
    /// `.mubi_i(mubi8_and_lo(init_locked, access_i.write_lock))`, is the value
    /// of the call in the instantiating module (IEEE 1800-2023 23.3.2.2): a
    /// variable of the function's result type that a continuous assignment
    /// of the module computes, under the instance's condition, which the
    /// port then takes. A connection reads no subroutine itself.
    ///
    /// It runs before the bodies are validated, which checks the calls of
    /// the continuous assignments as those of any other (13.4.1).
    pub(super) fn hoist_call_actuals(&mut self) {
        // Most connections are just wires. Leave even large constant
        // index trees in place and avoid building name and result tables
        // for modules with no calls in their port operands.
        if !self
            .instances
            .iter()
            .flat_map(|i| &i.port_connections)
            .any(|c| c.actual_expr.as_ref().is_some_and(may_hoist))
        {
            return;
        }
        let mut taken = self
            .ports
            .iter()
            .map(|port| port.name.clone())
            .chain(self.signals.iter().map(|signal| signal.name.clone()))
            .chain(self.instances.iter().map(|instance| instance.name.clone()))
            .chain(
                self.parameters
                    .iter()
                    .chain(&self.imported.parameters)
                    .map(|parameter| parameter.name().to_string()),
            )
            .collect::<HashSet<_>>();
        // The result type of each function: as declared, for an aggregate
        // such as an unpacked array or a tagged union, whose declaration the
        // scope keeps; otherwise a vector of the result's width and kind.
        let result_types: HashMap<String, Type> = self
            .subroutines
            .iter()
            .chain(
                self.imported
                    .subroutines
                    .iter()
                    .map(|subroutine| &**subroutine),
            )
            .filter(|subroutine| !subroutine.is_task)
            .filter_map(|subroutine| {
                let declared = self
                    .functions
                    .get(&subroutine.name)
                    .or_else(|| self.imported.functions.get(&subroutine.name))
                    .and_then(|function| function.return_type.clone());
                let r#type =
                    declared.or_else(|| subroutine.return_type.as_ref().and_then(ast_type_of))?;
                Some((subroutine.name.clone(), r#type))
            })
            .collect();
        let component = |text: &str| {
            text.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>()
        };
        let mut hoisted = 0usize;
        let mut signals = Vec::new();
        let mut processes = Vec::new();
        // An actual of an instance array is connected to each instance, or
        // each takes a part-select of it (IEEE 1800-2023 23.3.3.5, 28.3.6):
        // it names no element, so the elements share the one value of the
        // call, which the frontend distributes as any other expression.
        for instance in &mut self.instances {
            for connection in &mut instance.port_connections {
                if !connection.actual_expr.as_ref().is_some_and(may_hoist) {
                    continue;
                }
                let actual = connection.actual_expr.take().unwrap();
                let original = actual.clone();
                let (signals_before, processes_before) = (signals.len(), processes.len());
                let prefix = format!(
                    "{}_{}",
                    component(&instance.name),
                    component(&connection.formal)
                );
                // Each call in the actual, also inside an operator such as
                // `f(a) + 1`, is replaced by a variable holding its value.
                let mut hoist = |call: &Expr| -> Option<String> {
                    let Expr::Call {
                        callee: Callee::Subroutine(name),
                        ..
                    } = call
                    else {
                        return None;
                    };
                    let r#type = result_types.get(name)?;
                    // A name the module does not declare otherwise.
                    let hidden = loop {
                        let hidden = format!("__port_call{hoisted}_{prefix}");
                        hoisted += 1;
                        if taken.insert(hidden.clone()) {
                            break hidden;
                        }
                    };
                    signals.push(Signal::new(hidden.clone(), r#type.clone()));
                    processes.push(CombProcess::new(
                        CombProcessKind::ContinuousAssign,
                        instance.condition.clone(),
                        vec![Assignment::new(LValue::Ident(hidden.clone()), call.clone())],
                    ));
                    Some(hidden)
                };
                let rewritten = hoist_calls(actual, &mut hoist);
                // The actual reevaluates when any operand changes, calling
                // the function again (IEEE 1800-2023 10.3.2, 23.3.3): a call
                // inside an operator is hoisted only when it is the only one
                // and the rest of the actual reads no variable, so that only
                // the call's own operands trigger it. Otherwise the actual
                // stays.
                let hidden: HashSet<&str> = signals[signals_before..]
                    .iter()
                    .map(|signal: &Signal| signal.name.as_str())
                    .collect();
                // Two calls would also each reevaluate the other: one call
                // only, whose operands are all the actual's.
                if matches!(&rewritten, Expr::Ident(_))
                    || hidden.len() == 1 && reads_no_variable(&rewritten, &hidden)
                {
                    connection.actual_expr = Some(rewritten);
                } else {
                    signals.truncate(signals_before);
                    processes.truncate(processes_before);
                    connection.actual_expr = Some(original);
                }
            }
        }
        self.signals.extend(signals);
        self.comb_processes.extend(processes);
    }

    /// The module the scope elaborated to.
    pub(super) fn finish(
        self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        symbols: Option<scope::ScopeSymbols>,
        imported_parameters: Vec<Parameter>,
    ) -> Module {
        let mut interface_scope_names = self
            .imported
            .interface_types
            .keys()
            .chain(self.imported.interface_arrays.keys())
            .cloned()
            .collect::<Vec<_>>();
        interface_scope_names.sort_unstable();
        interface_scope_names.dedup();
        // An instance's ref port can alias an ordinary module port.
        // Identify interface ports by their declarations in both views.
        let interface_handles = virtual_interfaces::handles(session, self.imported);
        let home_handles = virtual_interfaces::home_handles(self.imported);
        let mut interface_port_arrays: Vec<_> =
            self.imported
                .interface_arrays
                .iter()
                .filter(|(_, array)| {
                    array.elements.first().is_some_and(|element| {
                        self.imported.interface_port_handles.contains(element)
                    })
                })
                .map(|(port, array)| (port.clone(), array.elements.clone()))
                .collect();
        interface_port_arrays.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let (module_classes, module_methods) = module_overrides::module_classes(
            syntax_tree,
            session,
            &self.const_env,
            &self.name,
            &self.parameters,
            &self.signals,
        );
        let mut signals = self.signals;
        if module_classes
            .as_ref()
            .is_some_and(|classes| !classes.instance_fields.is_empty())
        {
            signals.push(module_overrides::identity_signal());
        }

        let elaboration_messages: Vec<_> = self
            .imported
            .elaboration_messages
            .iter()
            .cloned()
            .map(|mut msg| {
                msg.module = self.name.clone();
                msg
            })
            .chain(self.elaboration_messages)
            .collect();

        Module {
            name: self.name,
            program: self.program,
            unconnected_drive: self.unconnected_drive,
            enum_literals: self.enum_literals,
            generated_parameters: self.generated_parameters,
            interface_scope_names,
            interface_handles,
            interface_port_arrays,
            instance_aliases: self.imported.instance_aliases.clone(),
            home_handles,
            module_classes,
            module_methods,
            parameters: self.parameters,
            ports: self.ports,
            signals,
            instances: self.instances,
            assignments: crate::assignment_view::AssignmentView::new(),
            comb_processes: self.comb_processes,
            ff_processes: self.ff_processes,
            initial_processes: self.initial_processes,
            imported_from: (self.locals.len(), self.subroutines.len()),
            locals: self
                .locals
                .into_iter()
                .map(Arc::new)
                .chain(self.imported_locals)
                .collect(),
            subroutines: self
                .subroutines
                .into_iter()
                .map(Arc::new)
                .chain(self.imported_subroutines)
                .collect(),
            dpi_properties: dpi::properties(
                &self.dpi_imports,
                &self.imported.hierarchical_subroutines,
                session
                    .classes
                    .values()
                    .map(|(class, _)| class.as_ref())
                    .chain(
                        self.imported
                            .classes
                            .iter()
                            .chain(&self.imported.object_classes)
                            .map(Arc::as_ref),
                    ),
            ),
            dpi_imports: self.dpi_imports,
            constant_functions: syntax_tree.functions.clone(),
            symbolic_functions: self.functions,
            declaration_subroutines: self.declaration_subroutines,
            imported_parameters,
            elaboration_messages,
            symbols,
        }
    }
}

// Match the operands of map_children. Bounds and counts are not
// rewritten. Leave the short-circuit and sensitivity rules to hoist_calls.
fn may_hoist(expr: &Expr) -> bool {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => false,
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            may_hoist(expr)
        }
        Expr::Call { .. } => true,
        _ => virtual_interfaces::children(expr)
            .into_iter()
            .any(may_hoist),
    }
}

/// `expr` with each outermost subexpression that `hoist` takes replaced by
/// the variable it names. A call that the expression evaluates only under a
/// condition, in a branch of a conditional operator or the right operand of
/// a short-circuit operator (IEEE 1800-2023 11.4.7, 11.4.11), stays: its
/// variable would evaluate it unconditionally.
fn hoist_calls(expr: Expr, hoist: &mut dyn FnMut(&Expr) -> Option<String>) -> Expr {
    if let Some(hidden) = hoist(&expr) {
        return Expr::Ident(hidden);
    }
    match expr {
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: Box::new(hoist_calls(*condition, hoist)),
            then_expr,
            else_expr,
        },
        Expr::Binary {
            left,
            op: op @ (BinaryOp::LogicAnd | BinaryOp::LogicOr),
            right,
        } => Expr::Binary {
            left: Box::new(hoist_calls(*left, hoist)),
            op,
            right,
        },
        expr => virtual_interfaces::map_children(expr, &mut |child| hoist_calls(child, hoist)),
    }
}

/// Whether `expr` reads no variable but those `hidden` names, and calls
/// nothing: its value changes only with theirs.
fn reads_no_variable(expr: &Expr, hidden: &HashSet<&str>) -> bool {
    match expr {
        Expr::Ident(name) => hidden.contains(name.as_str()),
        Expr::Call { .. } => false,
        Expr::Select { expr, msb, lsb, .. } => {
            constant_bound(msb) && constant_bound(lsb) && reads_no_variable(expr, hidden)
        }
        _ => virtual_interfaces::children(expr)
            .into_iter()
            .all(|child| reads_no_variable(child, hidden)),
    }
}

/// Whether select bound `bound` names nothing: no variable, no call.
fn constant_bound(bound: &ConstExpr) -> bool {
    match bound {
        ConstExpr::Literal(_) => true,
        ConstExpr::Ident(_) | ConstExpr::Function { .. } => false,
        ConstExpr::Select { expr, bit } => constant_bound(expr) && constant_bound(bit),
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            constant_bound(expr) && constant_bound(msb) && constant_bound(lsb)
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => constant_bound(expr),
        ConstExpr::Binary { left, right, .. } => constant_bound(left) && constant_bound(right),
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => constant_bound(condition) && constant_bound(then_expr) && constant_bound(else_expr),
    }
}

/// The declared type of a result of IR type `r#type`: its declaration's,
/// or a vector of its width, kind and sign.
fn ast_type_of(r#type: &crate::ir::Type) -> Option<Type> {
    if let Some(container) = r#type.container() {
        return Some(container.clone());
    }
    if !r#type.unpacked_ranges().is_empty() || r#type.class().is_some() {
        return None;
    }
    let kind = match r#type.kind() {
        crate::ir::TypeKind::Real => return type_binding::builtin_type("real", None),
        crate::ir::TypeKind::Shortreal => return type_binding::builtin_type("shortreal", None),
        crate::ir::TypeKind::String => return type_binding::builtin_type("string", None),
        crate::ir::TypeKind::Bit => TypeKind::Bit,
        crate::ir::TypeKind::Logic | crate::ir::TypeKind::Implicit => TypeKind::Logic,
        crate::ir::TypeKind::Reg => TypeKind::Reg,
        _ => return None,
    };
    let width = r#type.resolved_width()?;
    let mut ast = Type::new(kind);
    ast.is_signed = r#type.is_signed();
    if width > 1 || !r#type.packed_ranges().is_empty() {
        ast.packed_ranges = vec![PackedRange::new(
            ConstExpr::Literal((width - 1).to_string()),
            ConstExpr::Literal("0".to_string()),
        )];
    }
    Some(ast)
}

/// The names of the locals of `subroutine`: its formals, its result and the
/// variables it declares.
pub(super) fn subroutine_locals(subroutine: &Subroutine) -> Vec<String> {
    let mut names: Vec<String> = subroutine
        .params
        .iter()
        .map(|param| param.name.clone())
        .chain(subroutine.return_var.clone())
        .chain(subroutine.automatic_locals.iter().cloned())
        .chain(subroutine.persistent_locals.iter().cloned())
        .collect();
    declared_locals(&subroutine.body, &mut names);
    names
}

fn declared_locals(body: &[Stmt], names: &mut impl Extend<String>) {
    for stmt in body {
        stmt.walk(&mut |stmt| {
            if let crate::procedural::StmtBase::Local { name, .. } = stmt {
                names.extend([name.clone()]);
            }
        });
    }
}

/// A bound interface contributes processes as well as subroutines.
/// Lowering initializes each block local, even if no expression reads it.
pub(super) fn process_names(body: &[Stmt], names: &mut HashSet<String>) {
    declared_locals(body, names);
    body_names(body, names);
}

/// Add to `names` every name the body of `subroutine` reads, writes or
/// calls.
pub(super) fn subroutine_names(subroutine: &Subroutine, names: &mut HashSet<String>) {
    body_names(&subroutine.body, names);
}

/// Add to `names` every name `expr` reads or calls.
pub(super) fn expression_names(expr: &Expr, names: &mut HashSet<String>) {
    match expr {
        Expr::Ident(name)
        | Expr::Call {
            callee: Callee::Subroutine(name),
            ..
        } => {
            names.insert(name.clone());
        }
        _ => {}
    }
    for child in virtual_interfaces::children(expr) {
        expression_names(child, names);
    }
}

/// Add to `names` every name the statements `body` read, write or call.
fn body_names(body: &[Stmt], names: &mut HashSet<String>) {
    for stmt in body {
        let mut exprs = Vec::new();
        let mut written = Vec::new();
        let mut called = Vec::new();
        stmt.visit(
            &mut |expr| exprs.push(expr),
            &mut |lvalue| {
                if let LValue::Ident(name) | LValue::Select { name, .. } = lvalue {
                    written.push(name);
                }
            },
            &mut |name| called.push(name),
        );
        for expr in exprs {
            expression_names(expr, names);
        }
        names.extend(written.into_iter().cloned());
        names.extend(called.into_iter().map(str::to_owned));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_actuals_only_search_for_calls_in_expression_operands() {
        let bit = |expr| Expr::Select {
            expr: Box::new(expr),
            msb: ConstExpr::Literal("3".into()),
            lsb: ConstExpr::Literal("3".into()),
            signed: false,
        };
        let signal = bit(Expr::Ident("bus".into()));
        let plain = Expr::Concat(vec![signal, Expr::Literal("2'b10".into())]);
        assert!(!may_hoist(&plain));
        let call = Expr::Call {
            callee: Callee::Subroutine("f".into()),
            args: vec![],
            arg_order: vec![],
        };
        let combined = Expr::Binary {
            left: Box::new(plain),
            op: BinaryOp::Add,
            right: Box::new(bit(call)),
        };
        assert!(may_hoist(&combined));
    }
}
