//! The constants of a scope: its parameters, types and enumeration members.

use super::*;

impl ScopeElaboration<'_> {
    /// The types of the constants that an item of the scope may name: its
    /// parameters, which hide a constant of the same name of a package it
    /// uses (IEEE 1800-2023 26.3), its enumeration members and the
    /// constants of those packages.
    pub(super) fn enum_constant_types(&self) -> HashMap<String, semantic_types::ConstantType> {
        let mut constant_types = self.imported.constant_types.clone();
        constant_types.extend(self.enum_constants.declarations.clone());
        parameters::hide_constant_types(&mut constant_types, &self.parameters);
        constant_types
    }

    /// The elaborated scope that names the covergroup types the scope
    /// declares (see `covergroups::scope_names`), once its parameters are
    /// known: its name and a hash of what tells its specializations apart
    /// (IEEE 1800-2023 6.22). That is the value of each value parameter
    /// with its resolved type, which a parameter without a type takes from
    /// its value (6.20.2); the elements of each unpacked array parameter,
    /// or the pattern its instance binds when they are not constants of the
    /// scope; and the semantic type of each type parameter. Instances that
    /// give a parameter the same value of the same type share the types,
    /// however they write the value, and whether they take a default or
    /// write it.
    pub(super) fn covergroup_scope(
        &self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Converted<Arc<str>> {
        use std::hash::{Hash, Hasher};
        let mut values = Vec::new();
        // The types of the parameters before each one, which its value may
        // name, as binding them collects them.
        let mut types = HashMap::default();
        for parameter in &self.parameters {
            let name = parameter.name();
            let r#type = dimensions::parameter_type_from_const_env(&self.const_env, name)
                .or_else(|| parameter.resolved_type(&types));
            if let Some(r#type) = r#type {
                types.insert(name.to_owned(), r#type);
            }
            let unbounded = parameters::unbounded_parameter_marker(name);
            let value = if self.const_env.get(&unbounded) == Some(&1) {
                "$".to_owned()
            } else if let Some(value) = self.const_env.get(name) {
                value.to_string()
            } else {
                // A real value, or one with unknown bits or wider than the
                // numeric constants hold: by its literal, or by the
                // expression, whose operands are hashed with their own
                // parameters.
                parameter
                    .value()
                    .map(|value| literal_text(value, parameter.floating.is_some()))
                    .unwrap_or_default()
            };
            let r#type = match r#type {
                Some(ExprType { width, signed }) => {
                    format!("{width}{}", if signed { "s" } else { "" })
                }
                None => String::new(),
            };
            values.push((
                name.to_owned(),
                format!(
                    "{:?}{}{type}={value}",
                    parameter.floating,
                    if parameter.declared_is_2state {
                        "b"
                    } else {
                        "l"
                    },
                ),
            ));
        }
        for parameter in &self.array_parameters {
            let name = parameter.signal.name();
            let elements = parameters::element_keys(name, &self.const_env);
            let value = if elements.is_empty() {
                parameter.bound_text(&mut session.types)
            } else {
                elements
                    .iter()
                    .map(|key| {
                        self.const_env
                            .get(key)
                            .map_or_else(String::new, i128::to_string)
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            };
            values.push((name.to_owned(), format!("[]={value}")));
        }
        for name in type_parameters::names(syntax_tree)? {
            let value = match self.type_aliases.get(&name) {
                Some(ty) => match semantic_types::of_type(
                    &mut session.types,
                    &syntax_tree.functions,
                    ty,
                    &self.const_env,
                ) {
                    Some(id) => format!("{id:?}"),
                    None => format!("{ty:?}"),
                },
                None => String::new(),
            };
            values.push((name, format!("type={value}")));
        }
        values.sort();
        let mut hasher = fxhash::FxHasher::default();
        values.hash(&mut hasher);
        // The display name of a nested module can refer to a different
        // declaration in another parent, even with identical parameters.
        let key = syntax_tree.module_key(syntax_tree.root_unit()?);
        Ok(format!("{key}#{:016x}", hasher.finish()).into())
    }

    /// The parameters, constants, types, enumeration members and array parameters
    /// of the scope. Returns the context that calls its constant functions, which
    /// the later phases bind in.
    pub(super) fn constants<'t>(
        &mut self,
        syntax_tree: &AnalysisContext<'t>,
        session: &mut Session,
    ) -> Result<AnalysisContext<'t>, AnalyzerError> {
        let imported = &self.imported.constant_functions;
        let with_imported = |mut functions: const_functions::ConstantFunctions| {
            functions.extend_missing(imported);
            functions
        };
        // The scope's tables are shared with the contexts that bind in it.
        // Its classes see the constants it imports from the start, before
        // its own are known.
        self.const_env = self.imported.const_env.clone().into();
        self.sync_parameter_literals(session, HashMap::default());
        self.type_aliases = type_aliases_from_scope(syntax_tree, session)?.into();
        self.declare_class_scopes(syntax_tree, session);
        // Constant functions see the module constants known so far, by
        // their values and declaration types; they are collected again once
        // the parameters are known.
        let has_functions = const_functions::has_local_functions(syntax_tree);
        #[cfg(test)]
        let has_functions = has_functions || FORCE_FUNCTION_INPUTS.get();
        let preliminary = if has_functions {
            syntax_tree.with_functions(with_imported(const_functions::module_constant_functions(
                syntax_tree,
                session,
                &self.imported.const_env,
                &self.type_aliases,
                &self.constant_types(),
                &self.imported.parameter_values,
            )))
        } else {
            syntax_tree.with_functions(with_imported(Default::default()))
        };
        let syntax_tree = &preliminary;
        let local_parameters = !self.is_package
            && self.type_aliases.is_empty()
            && self.imported.const_env.is_empty()
            && self.imported.constant_types.is_empty()
            && self.imported.parameter_values.is_empty();
        self.parameters = parameters_from_scope(
            syntax_tree,
            session,
            &self.type_aliases,
            &self.imported.const_env,
            self.applicable_parameter_overrides,
        )?;
        let mut parameter_names = HashSet::default();
        if let Some(parameter) = self
            .parameters
            .iter()
            .find(|parameter| !parameter_names.insert(parameter.name()))
        {
            return Err(AnalyzerError::DuplicateParameter {
                module: self.name.clone(),
                name: parameter.name().to_string(),
            });
        }
        apply_parameter_overrides(&mut self.parameters, self.applicable_parameter_overrides)?;
        // A parameter may take its value from a constant of a package the
        // scope uses, such as `AllPagesW = rp::W` that sizes a type of the
        // scope (IEEE 1800-2023 26.3): bind the scope's parameters with the
        // imported constants, as the second pass below does.
        self.const_env = self.imported.const_env.clone().into();
        let literals = parameters::extend_const_env_with_imported_parameters(
            syntax_tree,
            session,
            &mut self.const_env,
            &self.parameters,
            &self.imported.parameter_values,
        );
        self.sync_parameter_literals(session, literals);
        // A virtual interface's signature can omit a default or supply a
        // value converted by the declared parameter type. Its subroutines
        // are bound with all values explicit (25.9). Give their types the
        // same identity before binding enumeration members and signals.
        if !self.parameters.is_empty()
            && syntax_tree
                .root_unit()
                .is_ok_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface)
        {
            let mut values = self.applicable_parameter_overrides.clone();
            for parameter in &self.parameters {
                if !parameter.is_local
                    && let Some(&value) = self.const_env.get(parameter.name())
                {
                    values.insert(
                        parameter.name().to_owned(),
                        parameters::const_expr_from_i128(value),
                    );
                }
            }
            let types = type_parameters::names(syntax_tree)?
                .into_iter()
                .filter_map(|name| self.type_aliases.get(&name).cloned().map(|ty| (name, ty)))
                .collect::<Vec<_>>();
            session.scope = Some(source::analysis_scope(
                &self.name,
                &values,
                &types,
                &[],
                None,
                &mut session.types,
            ));
        }
        // Hold the first evaluation through the declarations that can add
        // bindings. Keep the same snapshot only for a self-contained list
        // of integral parameters whose inputs cannot change on a later pass.
        let self_contained = local_parameters
            && !self.parameters.is_empty()
            && self
                .applicable_parameter_overrides
                .values()
                .all(|v| matches!(v, ConstExpr::Literal(_)))
            && fixed_parameters(syntax_tree, &self.parameters, &self.const_env)?;
        #[cfg(test)]
        let self_contained = self_contained && !DISABLE_REUSE.get();
        let initial = self_contained.then(|| self.const_env.clone());
        self.declare_class_scopes(syntax_tree, session);
        self.type_aliases = types::type_aliases_from_scope_with_env_deferred(
            syntax_tree,
            session,
            &self.const_env,
        )?
        .into();
        self.declare_class_scopes(syntax_tree, session);
        // The elements of the array parameters are constants of the scope
        // also for the declarations bound before the array parameters are
        // collected again below: the parameters of the second pass, the
        // enumeration members and the constant functions. The type of an
        // array parameter may not be formed yet, such as a packed structure
        // with a member sized by a constant the second pass binds from a
        // package: its elements are published by the call after that pass,
        // which reports what still fails.
        let _ = self.publish_array_elements(syntax_tree, session, self_contained);
        self.enum_constants = enum_member_constants_from_scope(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
            self.applicable_parameter_overrides,
        )?;
        self.enum_constants.extend_const_env(&mut self.const_env);
        // Only members declared in this module have a hierarchical name
        // here (IEEE 1800-2023 6.19, 23.6). Keep the specialized type and
        // the literal, including unknown bits and values wider than i128.
        if !self.is_package && !self.enum_constants.declarations.is_empty() {
            let mut literals = HashMap::default();
            for (name, binding) in &self.enum_constants.declarations {
                if let Some(Expr::Literal(literal)) = self.enum_constants.exprs.get(name) {
                    literals.insert(name.clone(), (literal.clone(), binding.declared_type()));
                }
            }
            self.enum_literals = Arc::new(literals);
        }
        self.enum_constants
            .extend_missing(&self.imported.enum_constants);
        session.scope_constant_types = self.constant_types();
        self.declare_class_scopes(syntax_tree, session);
        // Alias ranges may themselves contain casts sized by enum members.
        // Rebuild them before assigning declared parameter widths.
        self.type_aliases = types::type_aliases_from_scope_with_env_deferred(
            syntax_tree,
            session,
            &self.const_env,
        )?
        .into();
        self.declare_class_scopes(syntax_tree, session);
        let fixed = initial.is_some_and(|prior| prior == self.const_env)
            && self.enum_constants.declarations.is_empty()
            && self.enum_constants.numbers.is_empty()
            && self.type_aliases.is_empty()
            && self.array_parameters.is_empty();
        #[cfg(test)]
        if fixed {
            REUSED.set(REUSED.get() + 1);
        }
        if !fixed {
            self.rebind_parameters(syntax_tree, session)?;
        }
        // The parameters have their values: the covergroup types are named
        // by them from the type aliases below on.
        if !self.is_package {
            session.covergroup_scope = Some(self.covergroup_scope(syntax_tree, session)?);
        }
        self.declare_class_scopes(syntax_tree, session);
        self.type_aliases =
            type_aliases_from_scope_with_env(syntax_tree, session, &self.const_env)?.into();
        self.declare_class_scopes(syntax_tree, session);
        // The presence of local functions depends only on the syntax.
        // Without one, reuse the imported functions and their declarations.
        let parameter_values;
        let parameterized = if has_functions {
            // Contract dependency analysis must see module parameter references
            // before the normal procedural lowering substitutes default literals.
            let symbolic_parameters = self
                .parameters
                .iter()
                .map(|parameter| parameter.name().to_string())
                .collect();
            self.declaration_subroutines =
                with_imported(const_functions::symbolic_module_constant_functions(
                    syntax_tree,
                    session,
                    &self.const_env,
                    &self.type_aliases,
                    &self.constant_types(),
                    &self.imported.parameter_values,
                    &symbolic_parameters,
                    // The declarations describe the functions that the
                    // types of a module's header may call, which a package
                    // or compilation unit has none of.
                    if self.is_package {
                        procedural::ClassMethods::None
                    } else {
                        procedural::ClassMethods::StaticFunctions
                    },
                ))
                .declarations();
            parameter_values = parameter_value_env_with_imported(
                syntax_tree,
                session,
                &self.parameters,
                &self.const_env,
                self.imported,
            );
            syntax_tree.with_functions(with_imported(const_functions::module_constant_functions(
                syntax_tree,
                session,
                &self.const_env,
                &self.type_aliases,
                &self.constant_types(),
                &parameter_values,
            )))
        } else {
            self.declaration_subroutines = preliminary.functions.declarations();
            parameter_values = HashMap::default();
            preliminary
        };
        let syntax_tree = &parameterized;
        // No user calls occur in a fixed list. Installing the parameterized
        // functions therefore leaves all its values unchanged.
        if !fixed {
            let literals = parameters::extend_const_env_with_imported_parameters(
                syntax_tree,
                session,
                &mut self.const_env,
                &self.parameters,
                &self.imported.parameter_values,
            );
            self.sync_parameter_literals(session, literals);
        }
        self.declare_class_scopes(syntax_tree, session);

        self.publish_array_elements(syntax_tree, session, fixed)?;
        self.declare_class_scopes(syntax_tree, session);
        if !has_functions || self.array_parameters.is_empty() {
            return Ok(parameterized);
        }
        // A constant function may read an unpacked array parameter of the
        // scope, a variable there, by its shape (IEEE 1800-2023 13.4.3).
        let variables = self
            .array_parameters
            .iter()
            .map(|parameter| {
                (
                    parameter.signal.name().to_string(),
                    procedural::dimensions_from_type(parameter.signal.r#type()),
                )
            })
            .collect();
        let functions = with_imported(const_functions::module_constant_functions_with_variables(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
            &self.constant_types(),
            &parameter_values,
            &variables,
        ));
        Ok(syntax_tree.with_functions(functions))
    }

    fn sync_parameter_literals(&mut self, session: &mut Session, literals: HashMap<String, Expr>) {
        let own: HashSet<&str> = self.parameters.iter().map(Parameter::name).collect();
        let mut combined: HashMap<String, Expr> = self
            .imported
            .parameter_values
            .iter()
            .filter(|(name, value)| {
                !own.contains(name.as_str())
                    && !self.const_env.contains_key(*name)
                    && matches!(value, Expr::Literal(_))
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        for (name, value) in literals {
            if !self.const_env.contains_key(&name) && matches!(value, Expr::Literal(_)) {
                combined.insert(name, value);
            }
        }
        self.parameter_literals = combined.into();
        session.scope_parameter_literals = self.parameter_literals.clone();
        session.scope_constant_types = self.constant_types();
    }

    fn rebind_parameters(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Converted<()> {
        // Constant casts are evaluated while parameter syntax is lowered.
        // Repeat that lowering after enum constants become available so a
        // cast operand such as `byte_t'(ENUM_MEMBER)` is not permanently
        // discarded during the initial pass. Materialize only enum-member
        // references so exported parameter expressions retain dependencies
        // on other parameters for later specialization.
        let outer = session
            .enum_constant_types
            .replace(self.enum_constant_types().into_iter().collect());
        let parameters = parameters_from_scope(
            syntax_tree,
            session,
            &self.type_aliases,
            &self.const_env,
            self.applicable_parameter_overrides,
        );
        session.enum_constant_types = outer;
        self.parameters = parameters?;
        let own: HashSet<String> = self
            .parameters
            .iter()
            .map(|parameter| parameter.name().to_string())
            .collect();
        let own: HashSet<&str> = own.iter().map(String::as_str).collect();
        for parameter in &mut self.parameters {
            parameter.value = parameter.value.take().map(|value| {
                parameters::substitute_wide_imported_literals(
                    substitute_typed_parameter_literals(
                        value,
                        &self.enum_constants.numbers,
                        &self.enum_constants.types,
                    ),
                    &own,
                    &self.imported.parameter_values,
                )
            });
        }
        apply_parameter_overrides(&mut self.parameters, self.applicable_parameter_overrides)?;
        let literals = parameters::extend_const_env_with_imported_parameters(
            syntax_tree,
            session,
            &mut self.const_env,
            &self.parameters,
            &self.imported.parameter_values,
        );
        self.sync_parameter_literals(session, literals);
        Ok(())
    }

    /// Publish the elements of the scope's array parameters whose value is
    /// a constant as constants of the scope.
    fn publish_array_elements(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        self_contained: bool,
    ) -> Result<(), AnalyzerError> {
        // Both the scope and its generate blocks may contribute array
        // parameters. Without either source the two publication passes
        // can leave their initially empty tables alone.
        if generate::flat_without_parameters(syntax_tree) {
            return Ok(());
        }
        self.array_parameters = array_parameters::array_parameters_from_scope(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
            &self.parameters,
        )?;
        for parameter in &self.array_parameters {
            self.const_env.insert(
                parameters::unbounded_parameter_marker(&parameter.signal.name),
                0,
            );
        }
        // The elements of an array parameter whose value is a constant
        // are constants of the scope, each array after those before it:
        // an array may take its value from an earlier one. A type of the
        // scope may size a member by such an element, and so may the
        // element type of a later array parameter, whose elements a later
        // round publishes, until a round publishes no new constant.
        loop {
            if self.array_parameters.is_empty() {
                break;
            }
            let before = self.const_env.len();
            let values = parameter_value_env_with_imported(
                syntax_tree,
                session,
                &self.parameters,
                &self.const_env,
                self.imported,
            );
            let constant_types: ConstantTypes = self.enum_constant_types().into_iter().collect();
            let mut arrays: HashMap<String, Expr> =
                self.imported.array_parameter_values().collect();
            // An array names the arrays before it and those of the
            // packages the module uses by their shapes.
            let mut shapes =
                parameter_packed_dimensions_with_imported(&self.parameters, self.imported);
            for signal in self.imported.signals.iter().chain(
                self.array_parameters
                    .iter()
                    .map(|parameter| &parameter.signal),
            ) {
                shapes.insert(
                    signal.name().to_string(),
                    procedural::dimensions_from_type(signal.r#type()),
                );
            }
            for parameter in &self.array_parameters {
                let mut dims =
                    PackedDimensions::new(shapes.clone(), &self.const_env, &self.type_aliases);
                dims.parameter_values = values.clone().into();
                dims.array_parameter_values = arrays.clone().into();
                // A pattern item may be a member of an enumeration, of the
                // scope or of a package it uses: it has the enumeration's
                // type (IEEE 1800-2023 6.19.3).
                dims.constant_types = constant_types.clone();
                if let Some(elements) = parameter.constant_elements(syntax_tree, session, &dims) {
                    let members = parameters::element_member_markers(
                        &syntax_tree.functions,
                        &self.const_env,
                        parameter.signal.name(),
                        &parameter.signal.r#type().members,
                    );
                    for (key, value) in
                        parameters::element_markers(parameter.signal.name(), &elements)
                            .into_iter()
                            .chain(members)
                    {
                        self.const_env.insert(key, value);
                    }
                    arrays.insert(parameter.signal.name().to_string(), elements.value);
                }
            }
            if self.const_env.len() == before {
                break;
            }
            self.declare_class_scopes(syntax_tree, session);
            self.type_aliases = types::type_aliases_from_scope_with_env_deferred(
                syntax_tree,
                session,
                &self.const_env,
            )?
            .into();
            self.declare_class_scopes(syntax_tree, session);
            self.array_parameters = array_parameters::array_parameters_from_scope(
                syntax_tree,
                session,
                &self.const_env,
                &self.type_aliases,
                &self.parameters,
            )?;
        }
        // The array parameters of the generate blocks, whose conditions may
        // read the elements published above.
        let (local, generated_parameters) = array_parameters::generate_array_parameters(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
            // A type alias can change the interpretation of a declaration.
            (self_contained && self.type_aliases.is_empty()).then_some(&self.parameters),
        )?;
        self.generated_parameters = generated_parameters;
        for parameter in &local {
            self.const_env.insert(
                parameters::unbounded_parameter_marker(&parameter.signal.name),
                0,
            );
        }
        self.array_parameters.extend(local);
        Ok(())
    }

    /// Record the scope's tables as they stand as those of the classes it
    /// declares, before anything lays one of them out.
    fn declare_class_scopes(&self, syntax_tree: &AnalysisContext<'_>, session: &mut Session) {
        classes::specializations::declare_scopes(
            syntax_tree,
            session,
            &self.const_env,
            &self.type_aliases,
        );
    }

    /// Rejects the constructs the analysis would silently ignore. A parameter
    /// initializer that asks for the type of a port or signal is evaluated again
    /// with those declarations, and so are the constants that depend on it.
    pub(super) fn reject_ignored_constructs(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        if !self.imported.declarations_only {
            let validation_dimensions = |this: &Self| {
                let mut dims: ScopedMap<VariableDimensions> =
                    parameter_packed_dimensions_with_imported(&this.parameters, this.imported)
                        .into();
                for signal in this.imported.signals.iter().chain(
                    this.array_parameters
                        .iter()
                        .map(|parameter| &parameter.signal),
                ) {
                    if dims.get(signal.name()).is_none() {
                        dims.insert(
                            signal.name().to_string(),
                            procedural::dimensions_from_type(signal.r#type()),
                        );
                    }
                }
                dims
            };
            let parameter_values = parameter_value_env_with_imported(
                syntax_tree,
                session,
                &self.parameters,
                &self.const_env,
                self.imported,
            );
            match reject_silently_ignored_constructs(
                syntax_tree,
                session,
                &self.const_env,
                &self.type_aliases,
                &validation_dimensions(self),
                &parameter_values,
            ) {
                Ok(()) => {}
                // A parameter initializer may inspect a port or signal type
                // through `$bits`/`$size`. Collect declarations only when that
                // missing type metadata is the remaining validation failure, so
                // unsupported constructs keep their original diagnostics.
                Err(AnalyzerError::Unsupported(construct))
                    if construct == "constant cast expression" =>
                {
                    let preliminary_ports = ports_from_scope(
                        syntax_tree,
                        session,
                        &self.const_env,
                        &self.type_aliases,
                        self.header_ports,
                    )?;
                    let preliminary_signals = signals_from_scope(
                        syntax_tree,
                        session,
                        &self.const_env,
                        &self.type_aliases,
                    )?;
                    extend_const_env_with_variable_types(
                        &syntax_tree.functions,
                        &mut self.const_env,
                        preliminary_ports
                            .iter()
                            .map(|port| (port.name(), port.r#type()))
                            .chain(
                                preliminary_signals
                                    .iter()
                                    .map(|signal| (signal.name(), signal.r#type())),
                            ),
                    );
                    self.declare_class_scopes(syntax_tree, session);
                    self.parameters = parameters_from_scope(
                        syntax_tree,
                        session,
                        &self.type_aliases,
                        &self.const_env,
                        self.applicable_parameter_overrides,
                    )?;
                    for parameter in &mut self.parameters {
                        parameter.value = parameter.value.take().map(|value| {
                            substitute_typed_parameter_literals(
                                value,
                                &self.enum_constants.numbers,
                                &self.enum_constants.types,
                            )
                        });
                    }
                    apply_parameter_overrides(
                        &mut self.parameters,
                        self.applicable_parameter_overrides,
                    )?;
                    extend_const_env_with_parameters(
                        syntax_tree,
                        session,
                        &mut self.const_env,
                        &self.parameters,
                    );
                    self.declare_class_scopes(syntax_tree, session);
                    self.type_aliases =
                        type_aliases_from_scope_with_env(syntax_tree, session, &self.const_env)?
                            .into();
                    self.declare_class_scopes(syntax_tree, session);
                    self.array_parameters = array_parameters::array_parameters_from_scope(
                        syntax_tree,
                        session,
                        &self.const_env,
                        &self.type_aliases,
                        &self.parameters,
                    )?;
                    let (local, generated_parameters) =
                        array_parameters::generate_array_parameters(
                            syntax_tree,
                            session,
                            &self.const_env,
                            &self.type_aliases,
                            None,
                        )?;
                    self.generated_parameters = generated_parameters;
                    self.array_parameters.extend(local);
                    let parameter_values = parameter_value_env_with_imported(
                        syntax_tree,
                        session,
                        &self.parameters,
                        &self.const_env,
                        self.imported,
                    );
                    reject_silently_ignored_constructs(
                        syntax_tree,
                        session,
                        &self.const_env,
                        &self.type_aliases,
                        &validation_dimensions(self),
                        &parameter_values,
                    )?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Check the original syntax before reusing a successful numeric binding.
/// Casts, user calls and unresolved names can disappear during lowering. Every
/// reference must name an earlier declaration, including references in
/// packed bounds. Check the header and body in the same order as the binder.
fn fixed_parameters(
    tree: &AnalysisContext<'_>,
    parameters: &[Parameter],
    env: &ConstEnv,
) -> Converted<bool> {
    use celox_sv_syntax::{
        BodyItemKind, DataTypeKind, DimensionKind, ExprId, ExprKind, ParameterKind,
    };
    fn known(tree: &AnalysisContext<'_>, id: ExprId, names: &HashSet<&str>, budget: u8) -> bool {
        if budget == 0 {
            return false;
        }
        let child = |id| known(tree, id, names, budget - 1);
        match &tree.declarations().expression(id).kind {
            ExprKind::Name(n) => names.contains(n.spelling.as_str()),
            ExprKind::Literal(_) => true,
            ExprKind::Group(v) | ExprKind::Unary { expression: v, .. } => child(*v),
            ExprKind::Binary { left, right, .. } => child(*left) && child(*right),
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => child(*condition) && child(*then_expression) && child(*else_expression),
            // These builtins bind directly to a side-effect-free system
            // function. They do not consult subroutine or type declarations.
            ExprKind::Call {
                expression,
                arguments,
            } if let [argument] = arguments.as_slice()
                && argument.name.is_none()
                && matches!(&tree.declarations().expression(*expression).kind,ExprKind::Name(name)
                   if matches!(name.spelling.as_str(),"$clog2"|"$signed"|"$unsigned")) =>
            {
                argument.value.is_some_and(child)
            }
            _ => false,
        }
    }

    let declarations = tree.declarations();
    let Some(unit) = tree.scope_handle().unit(declarations) else {
        return Ok(false);
    };
    let body = tree
        .body_membership()?
        .into_iter()
        .filter_map(|id| match declarations.body_item(id).kind {
            BodyItemKind::Parameter(id) => Some(&declarations.parameter_declaration(id).parameters),
            _ => None,
        })
        .flatten();
    let mut names = HashSet::default();
    for (idx, syntax) in unit.parameters.iter().flatten().chain(body).enumerate() {
        let ParameterKind::Value {
            data_type,
            default: Some(value),
            dimensions,
        } = &syntax.kind
        else {
            return Ok(false);
        };
        let Some(bound) = parameters.get(idx) else {
            return Ok(false);
        };
        let ty = declarations.data_type(*data_type);
        let closed = |id| known(tree, id, &names, 32);
        if bound.name() != syntax.name.spelling
            || bound.floating.is_some()
            || !bound.members.is_empty()
            || !env.contains_key(bound.name())
            || !dimensions.is_empty()
            || !matches!(ty.kind, DataTypeKind::Implicit | DataTypeKind::Builtin(_))
            || !closed(*value)
            || !ty.packed_dimensions.iter().all(|d| {
                matches!(
                    d.kind,
                    DimensionKind::Range { left, right } if closed(left) && closed(right)
                )
            })
        {
            return Ok(false);
        }
        names.insert(syntax.name.spelling.as_str());
    }
    Ok(names.len() == parameters.len())
}

/// Parameter value `value` as the name of a covergroup type writes it (see
/// [`ScopeElaboration::covergroup_scope`]): a literal by the value it
/// denotes, a real one when the parameter is `real`, so that `4'b1x0z` and
/// `4'B1X0Z`, or `1.5` and `1.50`, are one value; another expression as it
/// is written.
fn literal_text(value: &ConstExpr, real: bool) -> String {
    if let ConstExpr::Literal(text) = value {
        let digits = text.replace('_', "");
        if real && let Ok(value) = digits.parse::<f64>() {
            return format!("r{:x}", value.to_bits());
        }
        if let Some(literal) = crate::typecheck::parse_integral_literal(text) {
            return format!(
                "{}{}'{:x}/{:x}",
                literal.width,
                if literal.signed { "s" } else { "" },
                literal.value,
                literal.mask
            );
        }
    }
    canonical_text::const_expr(value)
}

#[cfg(test)]
thread_local! {
    static FORCE_FUNCTION_INPUTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DISABLE_REUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn functionless_scopes_skip_constant_function_inputs() {
        fn analyze(text: &str) -> (crate::Ir, usize) {
            parameters::PARAMETER_VALUE_MATERIALIZATIONS.set(0);
            let source = crate::analyze_source_with_module_parameter_overrides(
                text,
                Path::new("function_inputs.sv"),
                "Top",
                &HashMap::default(),
            )
            .unwrap();
            (source, parameters::PARAMETER_VALUE_MATERIALIZATIONS.get())
        }

        for (source, local) in [
            (
                "module Top #(parameter N=5, parameter W=N+1)(output wire [W-1:0] out);
                localparam logic [3:0] A[0:1]='{4'hf,4'h1};
                assign out=A[0]+N;
             endmodule",
                false,
            ),
            (
                "package P;
                 function automatic int plus(int n); return n+1; endfunction
             endpackage
             module Top #(parameter int N=7)(output wire [N-1:0] out);
                import P::*;
                localparam int V=plus(N);
                assign out=V;
             endmodule",
                false,
            ),
            (
                "module Top #(parameter int N=7)(output wire [N-1:0] out);
                if (N>1) begin:g
                    function automatic int plus(int n); return n+N; endfunction
                    localparam int V=plus(2);
                    assign out=V;
                end
             endmodule",
                true,
            ),
        ] {
            let (current, count) = analyze(source);
            FORCE_FUNCTION_INPUTS.set(true);
            let (eager, baseline) = analyze(source);
            FORCE_FUNCTION_INPUTS.set(false);
            assert_eq!(current, eager);
            if local {
                assert_eq!(count, baseline);
            } else {
                assert!(count < baseline, "{count} vs {baseline} for {source}");
            }
        }
    }

    fn compare(text: &str, overrides: &[(&str, i128)]) -> usize {
        let path = Path::new("fixed_parameters.sv");
        let overrides = overrides.iter().map(|&(k, v)| (k.to_owned(), v)).collect();
        let analyze = || {
            crate::analyze_source_with_module_parameter_overrides(text, path, "Top", &overrides)
                .unwrap()
        };
        REUSED.set(0);
        let shared = analyze();
        let hits = REUSED.get();
        DISABLE_REUSE.set(true);
        let regular = analyze();
        DISABLE_REUSE.set(false);
        assert_eq!(shared, regular);
        hits
    }

    #[test]
    fn reuse_header_and_body_parameters_in_declaration_order() {
        let text = "module Top #(
                    parameter int W=6, parameter signed [W-1:0] MASK=-1,
                    parameter N=(W>2) ? W-1 : W
                )(output wire [N-1:0] q);
                    localparam [N-1:0] G=MASK;
                    localparam H=G+N;
                    assign q=H;
                endmodule";
        assert!(compare(text, &[]) > 0);
        assert!(compare(text, &[("W", 3)]) > 0);
    }

    #[test]
    fn generate_blocks_use_the_specialized_header_and_local_parameters() {
        let text = "module Top #(
                    parameter integer N=4, parameter logic [N-1:0] MASK='1
                  )(output wire [N-1:0] q);
                    localparam integer LAST=N-1;
                    for(genvar i=0; i<N; i++) begin: bits
                        localparam integer INDEX=LAST-i;
                        assign q[i]=MASK[INDEX];
                    end
                  endmodule";
        assert!(compare(text, &[]) > 0);
        assert!(compare(text, &[("N", 7), ("MASK", 13)]) > 0);
    }

    #[test]
    fn rebind_parameters_with_calls_casts_and_enum_members() {
        let text = "module Top(output wire [7:0] q);
                   typedef enum logic [7:0] {BASE=10} mode_t;
                   localparam int V=int'(BASE);
                   localparam W=$clog2(V);
                   assign q=W;
                 endmodule";
        assert_eq!(compare(text, &[]), 0);
        assert_eq!(
            compare(
                "module Top #(parameter W=8) (output wire [3:0] q);
                     function automatic int bits_for(int w); return $clog2(w); endfunction
                     localparam N=bits_for(W);
                     assign q=N; endmodule",
                &[]
            ),
            0
        );
    }

    #[test]
    fn closed_parameter_builtins_only_read_the_bound_prefix() {
        let source = "module Top #(parameter W=8, parameter N=$clog2(W))(output wire [N-1:0] q);
                        localparam int LOW=$signed(8'hfe);
                        localparam int HIGH=$unsigned(LOW[7:0]);
                        assign q=HIGH+LOW;
                     endmodule";
        // The selection is still outside the proof.
        assert_eq!(compare(source, &[]), 0);
        let closed = source.replace("LOW[7:0]", "LOW");
        assert!(compare(&closed, &[]) > 0);
        assert!(compare(&closed, &[("W", 257)]) > 0);
        let nested = "module Top #(parameter W=16, parameter B=$clog2((W+1)*2))
                     (output logic [B-1:0] q);
                       localparam int SIZE=$clog2($unsigned(W));
                       assign q=SIZE;
                   endmodule";
        assert!(compare(nested, &[]) > 0);
        assert!(compare(nested, &[("W", 63)]) > 0);
    }

    #[test]
    fn keep_four_state_parameter_masks_during_rebinding() {
        assert_eq!(
            compare(
                "module Top #(parameter [3:0] X=4'b1x0z)
                  (output wire [3:0] q);
                  localparam [3:0] Y=X;
                  assign q=Y; endmodule",
                &[]
            ),
            0
        );
    }
}
