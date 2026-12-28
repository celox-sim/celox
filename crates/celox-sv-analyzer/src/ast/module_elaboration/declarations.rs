//! The declarations of a scope: ports, signals, subroutine arguments, instances and functions.

use super::*;

impl ScopeElaboration<'_> {
    /// The ports and signals of the scope, with those of the packages it uses,
    /// and the static properties of its class specializations.
    pub(super) fn ports_and_signals(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        self.ports = ports_from_scope(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
            self.header_ports,
        )?;
        if let Some(port) = self.ports.iter().find(|port| port.r#type.holds_chandle()) {
            return Err(AnalyzerError::IllegalChandleUse {
                detail: format!("port `{}` of chandle type", port.name),
            }
            .with_location(port.site().cloned()));
        }
        self.ports.extend(self.imported.ports.iter().cloned());
        let mut port_names: HashSet<String> = HashSet::default();
        if let Some(port) = self
            .ports
            .iter()
            .find(|port| !port_names.insert(port.name().to_string()))
        {
            return Err(AnalyzerError::DuplicatePort {
                module: self.name.clone(),
                name: port.name().to_string(),
            }
            .with_location(port.site().cloned()));
        }
        // The static properties of each class specialization are variables
        // of the module (IEEE 1800-2023 8.9, 8.25). A class declaration
        // that names no visible type is an error also when nothing uses it.
        if let Some(error) = classes::specializations::collect(
            syntax_tree,
            session,
            &PackedDimensions::new(HashMap::default(), &self.const_env, &self.type_aliases),
        ) {
            return Err(error);
        }
        self.signals =
            signals_from_scope(syntax_tree, session, &self.const_env, &self.type_aliases)?;
        self.signals.extend(
            self.array_parameters
                .iter()
                .map(|parameter| parameter.signal.clone()),
        );
        // The array parameters of the packages the module uses are constant
        // signals of the module, like its own.
        self.signals.extend(self.imported.signals.iter().cloned());
        // A package declares its own variables: the references to them that
        // its imports carry, which the specializations of another package
        // share (see `Packages::analyze_packages`), are not taken.
        let own_package = match syntax_tree.root_unit() {
            Ok(unit) if unit.kind == celox_sv_syntax::UnitKind::Package => {
                Some(instances::normalize_identifier(&unit.name.spelling))
            }
            _ => None,
        };
        let declared = own_package.as_ref().map(|_| {
            self.signals
                .iter()
                .map(|signal| signal.name.clone())
                .collect::<HashSet<_>>()
        });
        self.signals.extend(
            self.imported
                .state_signals
                .iter()
                .filter(|signal| {
                    !(own_package.as_ref().is_some_and(|own| {
                        signal
                            .package_variable
                            .as_ref()
                            .is_some_and(|(package, _)| package == own)
                    }) && declared
                        .as_ref()
                        .is_some_and(|declared| declared.contains(&signal.name)))
                })
                .cloned(),
        );
        // The specializations of parameterized interfaces that the scope's
        // declarations name reach their instances like those the packages
        // name (25.9).
        let specialized = virtual_interfaces::specialization_signals(session, self.signals.iter());
        self.signals.extend(specialized);
        // The expressions of explicitly named ports may name the module's
        // variables and those it imports (23.2.1).
        self.explicit_port_types(syntax_tree, session)?;
        if let Some(port) = self.ports.iter().find(|port| port.r#type.holds_chandle()) {
            return Err(AnalyzerError::IllegalChandleUse {
                detail: format!("port `{}` of chandle type", port.name),
            });
        }
        for r#type in self
            .ports
            .iter()
            .map(Port::r#type)
            .chain(self.signals.iter().map(Signal::r#type))
        {
            validate_unpacked_dimension_sizes(
                &syntax_tree.functions,
                r#type.unpacked_ranges(),
                &self.const_env,
            )?;
        }
        let signal_names: HashSet<_> = self.signals.iter().map(Signal::name).collect();
        if let Some(parameter) = self.parameters.iter().find(|parameter| {
            port_names.contains(parameter.name()) || signal_names.contains(parameter.name())
        }) {
            return Err(AnalyzerError::Unsupported(format!(
                "parameter name collides with port or signal `{}`",
                parameter.name()
            )));
        }
        Ok(())
    }

    /// Give each explicitly named port the self-determined type of its
    /// expression (IEEE 1800-2023 23.2.2.2): the type of the object a simple
    /// identifier names or of the unpacked array element it selects, or an
    /// unsigned vector of the expression's width.
    /// The port's name is its own (23.2.2.2), which a declaration of the
    /// module may not share here, since the port is a variable of the
    /// module.
    fn explicit_port_types(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        if self.ports.iter().all(|port| port.expression().is_none()) {
            return Ok(());
        }
        // The expression references the module's declarations, or the
        // ports an ANSI header declares beside it.
        let declared: Vec<_> = self
            .ports
            .iter()
            .filter(|port| port.expression().is_none())
            .cloned()
            .collect();
        let dimensions = packed_dimensions_from_ports_and_signals(
            &declared,
            &self.signals,
            &self.const_env,
            &self.type_aliases,
        );
        for port in &mut self.ports {
            let Some(expression) = port.expression() else {
                continue;
            };
            if self
                .signals
                .iter()
                .any(|signal| signal.name() == port.name())
            {
                return Err(AnalyzerError::Unsupported(format!(
                    "explicitly named port `{}` named like a declaration of the module",
                    port.name()
                )));
            }
            let native = syntax_tree.declarations();
            let object = |name: &celox_sv_syntax::Name| {
                let name = instances::normalize_identifier(&name.spelling);
                self.signals
                    .iter()
                    .find(|signal| signal.name() == name)
                    .map(Signal::r#type)
                    .or_else(|| {
                        declared
                            .iter()
                            .find(|port| port.name() == name)
                            .map(Port::r#type)
                    })
            };
            // An identifier, or an element of an unpacked array, has the
            // type of the object or element.
            let mut base = expression;
            let mut selects = 0;
            let mut indexes = true;
            while let celox_sv_syntax::ExprKind::Select {
                expression,
                dimension,
            } = &native.expression(base).kind
            {
                indexes &= matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_));
                selects += 1;
                base = *expression;
            }
            if let celox_sv_syntax::ExprKind::Name(name) = &native.expression(base).kind
                && let Some(r#type) = object(name)
                && indexes
                && selects <= r#type.unpacked_ranges.len()
            {
                let mut r#type = r#type.clone();
                r#type.unpacked_ranges.drain(..selects);
                port.set_type(r#type);
                continue;
            }
            // Any other select or concatenation is an unsigned vector, of
            // two-state bits when the objects it references are (IEEE
            // 1800-2023 11.8.1).
            let mut two_state = true;
            let mut pending = vec![expression];
            while let Some(id) = pending.pop() {
                match &native.expression(id).kind {
                    celox_sv_syntax::ExprKind::Concatenation(parts) => pending.extend(parts),
                    celox_sv_syntax::ExprKind::Select { expression, .. } => {
                        pending.push(*expression)
                    }
                    celox_sv_syntax::ExprKind::Name(name) => {
                        two_state &=
                            object(name).is_some_and(|r#type| r#type.kind == TypeKind::Bit);
                    }
                    _ => two_state = false,
                }
            }
            let value = expression_binding::value(
                expression,
                syntax_tree.declarations(),
                syntax_tree,
                session,
                &dimensions,
            )?;
            let width = expr_static_width(syntax_tree, &value, &dimensions).ok_or_else(|| {
                AnalyzerError::Unsupported(format!(
                    "expression of explicitly named port `{}` of no constant width",
                    port.name()
                ))
            })?;
            let mut r#type = Type::new(if two_state {
                TypeKind::Bit
            } else {
                TypeKind::Logic
            });
            if width > 1 {
                r#type.packed_ranges.push(PackedRange::new(
                    ConstExpr::Literal((width - 1).to_string()),
                    ConstExpr::Literal("0".into()),
                ));
            }
            port.set_type(r#type);
        }
        Ok(())
    }

    /// The shapes of the ports and signals, the types of the constants and the
    /// values and dimensions of the parameters, as expressions of the scope see
    /// them.
    pub(super) fn declared_shapes(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) {
        self.packed_dimensions = packed_dimensions_from_ports_and_signals(
            &self.ports,
            &self.signals,
            &self.const_env,
            &self.type_aliases,
        );
        self.packed_dimensions.constant_types = self.constant_types();
        // `%m` in the body of an interface instance names the instance: its
        // sites name it (see `interface_binding::bind_instances`), and its
        // blocks and subroutines are named under it.
        self.packed_dimensions.scope_name = None;
        // Four-state parameter values cannot be represented by the numeric
        // environment. Keep their expressions for constant case analysis.
        self.packed_dimensions.parameter_values = parameter_value_env_with_imported(
            syntax_tree,
            session,
            &self.parameters,
            &self.const_env,
            self.imported,
        )
        .into();
        self.packed_dimensions
            .parameter_values
            .retain(|name, _| !self.const_env.contains_key(name));
        self.packed_dimensions
            .extend(parameter_packed_dimensions_with_imported(
                &self.parameters,
                self.imported,
            ));
        // The body of an interface analyzed by itself reads only names it
        // declares or imports (see `Packages::check_unreferenced_interfaces`).
        self.packed_dimensions.declared_values = syntax_tree.declared_values
            && syntax_tree
                .root_unit()
                .is_ok_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface);
    }

    /// The declaration types of the constants the scope sees: the enum
    /// constants and parameters of the packages it uses and its own, as far
    /// as they are known; a parameter has no binding until its type is.
    pub(super) fn constant_types(&self) -> ConstantTypes {
        let mut bindings = self.imported.constant_types.clone();
        bindings.extend(self.enum_constants.declarations.clone());
        for parameter in self.imported.parameters.iter().chain(&self.parameters) {
            bindings.remove(parameter.name());
            if let Some(ty) = &parameter.semantic_type {
                bindings.insert(parameter.name().into(), ty.clone());
            }
        }
        bindings.into_iter().collect()
    }

    /// The argument names, shapes and directions of the subroutines the scope may
    /// call: its own, those of the packages it uses and its DPI imports.
    pub(super) fn subroutine_arguments(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        // Instance connections may call subroutines, of the module or of the
        // packages it uses, with untyped assignment patterns.
        let (params, shapes, own) = procedural::subroutine_argument_names(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
        )?;
        self.subroutine_params = params;
        self.subroutine_shapes = shapes
            .into_iter()
            .map(|(name, shapes)| (name, Arc::new(shapes)))
            .collect();
        for (name, params) in &self.imported.subroutine_params {
            self.subroutine_params
                .entry(name.clone())
                .or_insert_with(|| params.clone());
        }
        for (name, shapes) in &self.imported.subroutine_shapes {
            self.subroutine_shapes
                .entry(name.clone())
                .or_insert_with(|| shapes.clone());
        }
        // The subroutines of the packages the module uses, by their qualified
        // names, as their declarations give them, and those that only their
        // lowered bodies make, such as inline randomizations; their imports
        // give them the names below.
        #[cfg(debug_assertions)]
        let declared = own.clone();
        let mut directions = (*self.imported.subroutine_directions).clone();
        directions.extend(own);
        for subroutine in &self.imported.subroutines {
            if !directions.contains_key(&subroutine.name) {
                directions.insert(
                    subroutine.name.clone(),
                    subroutine
                        .params
                        .iter()
                        .map(|param| param.direction)
                        .collect(),
                );
            }
        }
        #[cfg(debug_assertions)]
        self.check_signature_directions(&declared, &directions);
        self.dpi_items =
            generate::items(syntax_tree, session, &self.const_env, &self.type_aliases)?;
        self.packed_dimensions.generated_subroutines = Arc::new(
            generate::SubroutineInstances::collect(&self.dpi_items, syntax_tree.declarations()),
        );
        self.dpi_imports = dpi::imports(&self.dpi_items, syntax_tree, session, &self.type_aliases)?;
        // A direct DPI import has no SV body to copy. Bind the declaration
        // with the callee's types and the caller's hierarchical spelling.
        self.dpi_imports
            .extend_from_slice(&self.imported.hierarchical_dpi);
        for import in &self.dpi_imports {
            // Shapes check the actuals as assignments to the formals.
            self.subroutine_shapes.insert(
                import.name().to_string(),
                Arc::new(
                    import
                        .arguments()
                        .iter()
                        .filter_map(|argument| {
                            let ty = dpi::formal_type(session, argument)?;
                            let mut shape = procedural::dimensions_from_type(&ty);
                            shape.dpi.open = dpi::OpenArray::new(argument);
                            shape.dpi.sized = argument.is_array() && !argument.is_open();
                            shape.dpi.scalar_output = argument.is_output() && !argument.is_array();
                            Some(shape)
                        })
                        .collect(),
                ),
            );
            self.subroutine_params.insert(
                import.name().to_string(),
                import
                    .arguments()
                    .iter()
                    .map(|arg| arg.name().to_string())
                    .collect(),
            );
            let formal_directions = import
                .arguments()
                .iter()
                .map(|argument| dpi_direction(argument.direction()))
                .collect::<Vec<_>>();
            // A wrapper forwards open arrays. Keep the hidden callee's
            // directions visible to the const-ref write check.
            if let Some(hidden) = procedural::dpi_reports::wrapper_target(import, session) {
                directions.insert(hidden, formal_directions.clone());
            }
            directions.insert(import.name().to_string(), formal_directions);
        }
        // The symbols export these, the directions of the subroutines the
        // scope declares and those of the packages it uses.
        self.signature_directions = Arc::new(directions);
        // The subroutines of other instances that hierarchical names call,
        // and the names imports give package subroutines.
        let mut calls: Option<lifetimes::Directions> = None;
        for subroutine in &self.imported.hierarchical_subroutines {
            calls
                .get_or_insert_with(|| (*self.signature_directions).clone())
                .insert(
                    subroutine.name.clone(),
                    subroutine
                        .formals
                        .iter()
                        .map(|formal| formal.direction)
                        .collect(),
                );
        }
        for (name, target) in &self.imported.aliases {
            let known = calls.as_ref().unwrap_or(&self.signature_directions);
            if !known.contains_key(name)
                && let Some(directions) = known.get(target).cloned()
            {
                calls
                    .get_or_insert_with(|| (*self.signature_directions).clone())
                    .insert(name.clone(), directions);
            }
        }
        self.subroutine_directions = match calls {
            Some(calls) => Arc::new(calls),
            None => self.signature_directions.clone(),
        };
        self.packed_dimensions.subroutine_param_shapes = Arc::new(self.subroutine_shapes.clone());
        self.packed_dimensions.subroutine_directions = self.subroutine_directions.clone();
        self.packed_dimensions.subroutine_param_names = Arc::new(self.subroutine_params.clone());
        Ok(())
    }

    /// Check that the directions the symbols of the packages give are those
    /// of the bodies they carry, from which the directions were taken
    /// before declarations exported them: the scope binds the calls it bound
    /// before as it did. The declarations also give the directions of the
    /// subroutines whose bodies the scope does not carry.
    #[cfg(debug_assertions)]
    fn check_signature_directions(
        &self,
        own: &lifetimes::Directions,
        directions: &lifetimes::Directions,
    ) {
        if self.imported.declarations_only {
            return;
        }
        let differing = self
            .imported
            .subroutines
            .iter()
            .filter(|subroutine| !own.contains_key(&subroutine.name))
            .filter(|subroutine| {
                let from_body = subroutine
                    .params
                    .iter()
                    .map(|param| param.direction)
                    .collect::<Vec<_>>();
                directions.get(&subroutine.name) != Some(&from_body)
            })
            .map(|subroutine| subroutine.name.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert!(
            differing.is_empty(),
            "argument directions of the declarations differ from those of the bodies: {differing:?}"
        );
    }

    /// The values of the array parameters. Returns the processes that initialize
    /// them and the values of those that are packed.
    pub(super) fn array_parameter_values(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(Vec<InitialProcess>, HashMap<String, Expr>), AnalyzerError> {
        // Array parameters retain a constant value as well as their signal layout.
        // Bind their values in declaration order before child parameter arguments.
        for process in &self.imported.initial_processes {
            for statement in &process.body {
                if let Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs,
                    ..
                } = statement
                {
                    self.packed_dimensions
                        .array_parameter_values
                        .insert(name.clone(), rhs.clone());
                }
            }
        }
        let mut array_initial_processes = Vec::new();
        let mut packed_pattern_values = HashMap::default();
        for parameter in &self.array_parameters {
            let mut process =
                parameter.initial_process(syntax_tree, session, &self.packed_dimensions)?;
            // The value may name constants, such as enumeration members
            // (IEEE 1800-2023 6.19), which every other process is given as
            // values the same way.
            for stmt in &mut process.body {
                procedural::substitute_stmt_constants(
                    syntax_tree,
                    session,
                    stmt,
                    &self.const_env,
                    &self.enum_constants.exprs,
                );
            }
            if let Stmt::Assign { rhs, .. } = &mut process.body[0] {
                // Initialize the signal with the same folded value used by
                // elaboration, including wide and four-state parameter references.
                if let Some(value) =
                    parameters::array_parameter_literal(parameter.signal.name(), &self.const_env)
                {
                    *rhs = Expr::Literal(value);
                }
                self.packed_dimensions
                    .array_parameter_values
                    .insert(parameter.signal.name.clone(), rhs.clone());
                let name = parameter.signal.name();
                let shape = self
                    .packed_dimensions
                    .get(name)
                    .expect("array parameter shape");
                if shape.unpacked.is_empty()
                    && !shape.real
                    && !shape.string
                    && expression_binding::objects::shape_class(
                        shape,
                        syntax_tree,
                        session,
                        &self.packed_dimensions,
                    )
                    .is_none()
                {
                    // An integral value parameter is self-determined before
                    // conversion at a receiving declaration (6.20.2). The
                    // pattern's concatenation must retain its declared sign.
                    let signed = shape.signed;
                    let is_2state = shape.is_2state;
                    let width = expr_static_width(
                        syntax_tree,
                        &Expr::Ident(name.to_string()),
                        &self.packed_dimensions,
                    )
                    .ok_or_else(|| unsupported("packed pattern parameter width"))?;
                    let mut value = Expr::Resize {
                        expr: Box::new(rhs.clone()),
                        width,
                        signed,
                    };
                    if is_2state {
                        value = Expr::Unary {
                            op: UnaryOp::ToTwoState,
                            expr: Box::new(value),
                        };
                    }
                    let value = fold_const_integral_expr_preserving_mask(
                        syntax_tree,
                        session,
                        value,
                        &self.packed_dimensions.const_env,
                    );
                    self.packed_dimensions
                        .parameter_values
                        .insert(name.to_string(), value.clone());
                    packed_pattern_values.insert(name.to_string(), value);
                }
            }
            array_initial_processes.push(process);
        }
        Ok((array_initial_processes, packed_pattern_values))
    }

    /// The instances of the scope, whose names and generate scopes must not
    /// collide with its other declarations.
    pub(super) fn instances(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        let mut counter = procedural::first_local(syntax_tree, session);
        self.instances = locators::with_locals(
            session,
            &mut counter,
            &mut self.locals,
            &self.packed_dimensions,
            |session, scope| {
                instances_from_scope(
                    syntax_tree,
                    session,
                    &self.const_env,
                    scope,
                    self.interfaces,
                )
            },
        )?;
        let mut instance_names = HashSet::default();
        if let Some(instance) = self
            .instances
            .iter()
            .filter(|instance| {
                instance
                    .condition()
                    .and_then(|condition| {
                        eval_ast_const_expr(&syntax_tree.functions, condition, &self.const_env)
                    })
                    .is_none_or(|value| value != 0)
            })
            .find(|instance| !instance_names.insert(instance.name()))
        {
            return Err(AnalyzerError::DuplicateInstance {
                module: self.name.clone(),
                name: instance.name().to_string(),
            });
        }
        // A generate block shares its name space with the module's other
        // declarations (IEEE 1800-2023 27.6, 23.9).
        // The members of a variable of unpacked structure type are named
        // like declarations of a scope of the variable's name.
        let aggregates: HashSet<&str> = self
            .signals
            .iter()
            .filter(|signal| signal.is_aggregate(&session.types))
            .map(Signal::name)
            .collect();
        let scope_heads: HashSet<&str> = self
            .signals
            .iter()
            .filter(|signal| signal.hierarchical.is_none())
            .map(Signal::name)
            .chain(self.instances.iter().map(Instance::name))
            .filter_map(generate_scope_head)
            .filter(|head| !aggregates.contains(head))
            .collect();
        if let Some(conflict) = self
            .ports
            .iter()
            .map(Port::name)
            .chain(self.signals.iter().map(Signal::name))
            .chain(self.instances.iter().map(Instance::name))
            .find(|conflict| scope_heads.contains(conflict))
        {
            return Err(AnalyzerError::DuplicateGenerateScope {
                module: self.name.clone(),
                name: conflict.to_string(),
            });
        }
        Ok(())
    }

    /// The parameter values and functions that bodies see, and the return types
    /// of the functions, class methods and DPI imports. Expands the function calls
    /// of instance connections and completes the types of the scope.
    pub(super) fn functions(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        packed_pattern_values: HashMap<String, Expr>,
    ) -> Result<(), AnalyzerError> {
        self.parameter_values = parameter_value_env_with_imported(
            syntax_tree,
            session,
            &self.parameters,
            &self.const_env,
            self.imported,
        );
        self.parameter_values.extend(packed_pattern_values);
        for (name, value) in &self.enum_constants.exprs {
            self.parameter_values
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        let mut expression_signedness = self
            .ports
            .iter()
            .map(|port| (port.name().to_string(), port.r#type().is_signed()))
            .chain(
                self.signals
                    .iter()
                    .map(|signal| (signal.name().to_string(), signal.r#type().is_signed())),
            )
            .collect::<HashMap<_, _>>();
        expression_signedness.extend(
            parameter_types_from_const_env(&self.const_env)
                .into_iter()
                .map(|(name, r#type)| (name, r#type.signed)),
        );
        self.functions = functions_from_scope(
            syntax_tree,
            session,
            &self.const_env,
            &self.packed_dimensions,
        )?;
        for (name, function) in &self.imported.functions {
            self.functions
                .entry(name.clone())
                .or_insert_with(|| function.clone());
        }
        for (name, metadata) in &self.imported.function_return_types {
            self.packed_dimensions
                .function_return_types
                .entry(name.clone())
                .or_insert_with(|| metadata.clone());
        }
        self.packed_dimensions
            .function_return_types
            .extend(self.functions.iter().map(|(name, function)| {
                (
                    name.clone(),
                    FunctionReturnMetadata::from_function(function),
                )
            }));
        self.packed_dimensions
            .function_return_types
            .extend(self.dpi_imports.iter().filter_map(|import| {
                FunctionReturnMetadata::from_dpi(import, &mut session.types)
                    .map(|metadata| (import.name().to_string(), metadata))
            }));
        // Class methods are subroutines `class::method` (IEEE 1800-2023 8.6).
        dimensions::all_class_signatures(syntax_tree, session, &mut self.packed_dimensions);
        self.packed_dimensions.functions = Arc::new(self.functions.clone());
        self.packed_dimensions.expression_signedness = expression_signedness.clone().into();
        // A connection takes the values of the parameters that the numeric
        // environment cannot hold, as the bodies do: among them those wider
        // than 128 bits, also of a package, whose elements the generate scopes
        // of the instances leave as names. The other parameters stay names
        // that the frontend resolves through the numeric environment.
        let mut connection_literals: HashMap<String, Expr> = HashMap::default();
        if self
            .instances
            .iter()
            .any(|instance| !instance.port_connections.is_empty())
        {
            connection_literals.extend(
                self.parameter_values
                    .iter()
                    .filter(|(name, _)| !self.const_env.contains_key(*name))
                    .chain(&self.enum_constants.exprs)
                    .map(|(name, value)| (name.clone(), value.clone())),
            );
        }
        for instance in &mut self.instances {
            for connection in &mut instance.port_connections {
                if let Some(pattern) = &mut connection.bound_pattern {
                    pattern.resolve_types(&self.packed_dimensions)?;
                }
                connection.map_expressions(|expr| {
                    let expr =
                        expand_expr_calls(expr, &self.functions, &expression_signedness, 0, true);
                    substitute_expr_constants_with_parameter_literals(
                        syntax_tree,
                        session,
                        expr,
                        &self.const_env,
                        &connection_literals,
                    )
                });
            }
        }
        // Bodies now have the active module's declarations and function types.
        // Declaration-time queries still use syntax discovery while metadata
        // is incomplete; generated/procedural scopes overlay this complete base.
        self.packed_dimensions
            .bind_types(&mut session.types, &syntax_tree.functions);
        self.packed_dimensions.scope_types_complete = true;
        // Every type visible in the scope, so that a use of a name no type
        // has is an error (IEEE 1800-2023 6.18).
        self.packed_dimensions.type_declarations =
            Some(types::scope_type_declarations(syntax_tree)?);
        Ok(())
    }
}
