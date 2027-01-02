//! Elaboration of one module, package or compilation-unit scope.

use super::*;

mod bodies;
mod constants;
mod declarations;
mod design_dispatch;
mod elaboration_tasks;
mod finish;
mod implicit_nets;
pub(in crate::ast) mod link;
mod module_paths;
mod reachable_imports;
mod setup;
pub(super) use reachable_imports::{stmt_calls, subroutine_calls};

/// What a consumer of this scope needs in addition to the module itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exports {
    None,
    ClassArguments,
    All,
}

/// The state [`Module::from_selected_scope_once`] elaborates a scope in: what
/// the scope is elaborated for, and what the phases found of it so far. The
/// phases run in the order `from_selected_scope_once` calls them; a field
/// they find is empty until its phase ran. The session and the context that
/// binds in the scope are passed to each phase.
struct ScopeElaboration<'a> {
    name: String,
    /// See [`Module::is_program`].
    program: bool,
    /// See [`Module::unconnected_drive`].
    unconnected_drive: celox_sv_syntax::UnconnectedDrive,
    /// Whether the scope is a package or a compilation unit.
    is_package: bool,
    exports: Exports,
    /// Already selected for this specialization. Use the same map for
    /// validation and substitution even if a nested module's key differs
    /// from its declared name (23.4).
    applicable_parameter_overrides: &'a HashMap<String, ConstExpr>,
    interfaces: &'a InterfaceLookup<'a>,
    /// The symbols of the packages the scope uses.
    imported: &'a scope::ScopeSymbols,
    header_ports: Option<&'a port_owners::Selection<'a>>,
    /// The types the scope declares.
    type_aliases: SharedAliases,
    parameters: Vec<Parameter>,
    /// The constants of the scope and of the packages it uses.
    const_env: SharedEnv,
    enum_constants: EnumMemberConstants,
    enum_literals: crate::ir::EnumLiterals,
    /// The functions the types of the scope's header may call.
    declaration_subroutines: Vec<crate::ir::Subroutine>,
    array_parameters: Vec<array_parameters::ArrayParameter>,
    generated_parameters: crate::ir::GeneratedParameterLiterals,
    ports: Vec<Port>,
    signals: Vec<Signal>,
    /// What expressions of the scope see of its declarations.
    packed_dimensions: PackedDimensions,
    /// The argument names of each subroutine the scope may call.
    subroutine_params: HashMap<String, Vec<String>>,
    /// The declared shape of each argument of each of those subroutines.
    subroutine_shapes: HashMap<String, Arc<Vec<VariableDimensions>>>,
    subroutine_directions: Arc<lifetimes::Directions>,
    /// The argument directions of the scope's own subroutines and of those
    /// of the packages it uses, which its symbols export with their names
    /// and shapes: `subroutine_directions` without the names that only the
    /// scope's calls use.
    signature_directions: Arc<lifetimes::Directions>,
    /// The generate items the DPI imports were collected from. They are kept
    /// while the scope elaborates, as the tables of their scopes are.
    dpi_items: Arc<[generate::Item]>,
    dpi_imports: Vec<crate::ir::DpiImport>,
    instances: Vec<Instance>,
    /// The literal values of the parameters and enumeration members.
    parameter_values: HashMap<String, Expr>,
    /// Retained non-numeric parameter literals (four-state, wide, string, real)
    /// visible in the scope before full parameter value materialization.
    parameter_literals: SharedMap<Expr>,
    functions: HashMap<String, Function>,
    locals: Vec<LocalVariable>,
    /// The locals of the subroutines of the packages the scope uses (see
    /// `Self::lower_imported`), shared with the packages.
    imported_locals: Vec<Arc<LocalVariable>>,
    /// The subroutines of the packages the scope uses that its code reaches
    /// (see `Self::lower_imported`), shared with the packages.
    imported_subroutines: Vec<Arc<Subroutine>>,
    subroutines: Vec<Subroutine>,
    comb_processes: Vec<CombProcess>,
    ff_processes: Vec<FfProcess>,
    initial_processes: Vec<InitialProcess>,
    /// The functions called in the concurrent assertion operands of the
    /// bodies, checked with the other subroutines (see
    /// `procedural::BodyState::assertion_callees`).
    assertion_callees: Vec<String>,
    /// Non-fatal IEEE 1800-2023 §20.11 elaboration messages (`$warning`, `$info`).
    elaboration_messages: Vec<crate::ir::ElaborationDiagnostic>,
    /// Failing IEEE 1800-2023 §20.11 elaboration messages (`$error`, `$fatal`).
    elaboration_errors: Vec<crate::ir::ElaborationDiagnostic>,
    /// Tasks deferred until port/signal shapes are declared.
    deferred_elaboration_tasks: Vec<elaboration_tasks::DeferredElaborationTask>,
}

impl<'a> ScopeElaboration<'a> {
    fn new(
        tree: &'a AnalysisContext<'_>,
        name: String,
        interfaces: &'a InterfaceLookup<'a>,
        exports: Exports,
        header_ports: Option<&'a port_owners::Selection<'a>>,
    ) -> Self {
        let unit = tree.scope_handle().unit(tree.declarations());
        Self {
            name,
            program: unit.is_some_and(|u| u.kind == celox_sv_syntax::UnitKind::Program),
            unconnected_drive: unit.map_or(celox_sv_syntax::UnconnectedDrive::None, |u| {
                u.unconnected_drive
            }),
            is_package: unit.is_none_or(|u| u.kind == celox_sv_syntax::UnitKind::Package),
            exports,
            applicable_parameter_overrides: &tree.parameter_overrides,
            interfaces,
            imported: &tree.imported,
            header_ports,
            type_aliases: SharedAliases::default(),
            parameters: Vec::new(),
            const_env: SharedEnv::default(),
            enum_constants: EnumMemberConstants::default(),
            enum_literals: Default::default(),
            declaration_subroutines: Vec::new(),
            array_parameters: Vec::new(),
            generated_parameters: Default::default(),
            ports: Vec::new(),
            signals: Vec::new(),
            packed_dimensions: PackedDimensions::default(),
            subroutine_params: HashMap::default(),
            subroutine_shapes: HashMap::default(),
            subroutine_directions: Arc::default(),
            signature_directions: Arc::default(),
            dpi_items: Arc::default(),
            dpi_imports: Vec::new(),
            instances: Vec::new(),
            parameter_values: HashMap::default(),
            parameter_literals: SharedMap::default(),
            functions: HashMap::default(),
            locals: Vec::new(),
            imported_locals: Vec::new(),
            imported_subroutines: Vec::new(),
            subroutines: Vec::new(),
            comb_processes: Vec::new(),
            ff_processes: Vec::new(),
            initial_processes: Vec::new(),
            assertion_callees: Vec::new(),
            elaboration_messages: Vec::new(),
            elaboration_errors: Vec::new(),
            deferred_elaboration_tasks: Vec::new(),
        }
    }
}

/// The declaration environment used to prepare DPI callbacks. Stop before
/// collecting ports or subroutines: the native adapters do not exist yet.
/// In particular, array element constants must be published in the same
/// order as during ordinary instance elaboration.
pub(super) fn callback_declarations(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    overrides: &HashMap<String, ConstExpr>,
) -> Converted<(const_functions::ConstantFunctions, PackedDimensions)> {
    let modules = ModuleInterfaces::default();
    let interfaces = InterfaceLookup {
        configured: None,
        local: &modules,
        extra: &modules,
    };
    let name = tree
        .scope_handle()
        .unit(tree.declarations())
        .map_or(packages::UNIT, |unit| unit.name.value());
    let tree = tree.child(tree.syntax_tree, overrides);
    let mut scope = ScopeElaboration::new(&tree, name.into(), &interfaces, Exports::None, None);
    let parameterized = scope.constants(&tree, session)?;
    // A child can receive a whole array parameter by name. Bind its
    // shape and value before walking instance overrides, as in the
    // full module, without elaborating ports or procedural bodies.
    scope.parameter_signals();
    scope.declared_shapes(&parameterized, session);
    scope.array_parameter_values(&parameterized, session)?;
    Ok((parameterized.functions, scope.packed_dimensions))
}

impl Module {
    /// Analyze a module or a package. The scope starts from the `imported`
    /// symbols of the packages it uses.
    pub(super) fn from_scope_with_parameter_overrides(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        override_module_name: &str,
        parameter_overrides: &HashMap<String, ConstExpr>,
        interfaces: &InterfaceLookup<'_>,
        imported: Arc<scope::ScopeSymbols>,
    ) -> Result<Self, AnalyzerError> {
        Self::from_scope_with_symbols(
            syntax_tree,
            session,
            override_module_name,
            parameter_overrides,
            interfaces,
            imported,
            false,
        )
    }

    pub(super) fn from_scope_with_symbols(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        override_module_name: &str,
        parameter_overrides: &HashMap<String, ConstExpr>,
        interfaces: &InterfaceLookup<'_>,
        imported: Arc<scope::ScopeSymbols>,
        export_symbols: bool,
    ) -> Result<Self, AnalyzerError> {
        Self::from_selected_scope(
            syntax_tree,
            session,
            override_module_name,
            parameter_overrides,
            interfaces,
            imported,
            export_symbols,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_selected_scope(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        override_module_name: &str,
        parameter_overrides: &HashMap<String, ConstExpr>,
        interfaces: &InterfaceLookup<'_>,
        imported: Arc<scope::ScopeSymbols>,
        export_symbols: bool,
        header_ports: Option<&port_owners::Selection<'_>>,
    ) -> Result<Self, AnalyzerError> {
        for _ in 0..1024 {
            let revision = session.foreign.revision();
            let symbols = Self::with_specializations(syntax_tree, session, &imported)?;
            let declarations_only = symbols.declarations_only;
            let result = Self::from_selected_scope_once(
                syntax_tree,
                session,
                override_module_name,
                parameter_overrides,
                interfaces,
                Arc::new(symbols),
                export_symbols,
                header_ports,
                revision,
            );
            // A pass that made the declarations of specializations it asked
            // for is made again with them (see `classes::foreign::declare`).
            if session.foreign.revision() == revision {
                // Publish declarations now. The package pass hands over
                // method bodies after qualifying their free names.
                if session.foreign_batch {
                    if let Ok(module) = &result
                        && !declarations_only
                        && let Some(symbols) = &module.symbols
                    {
                        classes::foreign::record_declarations(syntax_tree, session, symbols);
                    }
                    return result;
                }
                if let Ok(module) = &result
                    && !declarations_only
                    && let Some(symbols) = &module.symbols
                {
                    classes::foreign::finish(syntax_tree, session, symbols)?;
                }
                if let Ok(module) = &result
                    && !declarations_only
                {
                    virtual_interface_calls::check_outward(session, module)?;
                }
                // Unless finishing made specializations the scope sees.
                if session.foreign.revision() == revision {
                    return result;
                }
            }
            session.classes.clear();
            session.class_specializations.clear();
            session.class_specialization_names.clear();
            session.foreign_error.take();
            session.foreign_names.clear();
        }
        Err(unsupported(
            "foreign class specialization discovery did not converge",
        ))
    }

    /// `imported`, the symbols of the packages a scope uses, with those of
    /// the specializations of package class templates that the scopes made.
    pub(super) fn with_specializations(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        imported: &scope::ScopeSymbols,
    ) -> Result<scope::ScopeSymbols, AnalyzerError> {
        let mut symbols = imported.clone();
        session.foreign.extend(syntax_tree, &mut symbols);
        // A specialization of a package class that names a class of the
        // compilation unit, such as `uvm_component_registry #(C)` for a
        // test that UVM creates by name, runs the class's methods and
        // static initializers: the scope uses the unit, as one naming
        // the class does (IEEE 1800-2023 3.12.1, 8.25).
        // Only the unit of this scope's source is taken, for an item
        // declared before the scope: another is not visible here
        // (3.12.1).
        if let Some(unit) = symbols.unit.take()
            && let Some(unit_symbols) = unit.taken(
                symbols
                    .classes
                    .iter()
                    .map(|class| class.name.as_str())
                    .chain(
                        symbols
                            .subroutines
                            .iter()
                            .map(|subroutine| subroutine.name.as_str()),
                    ),
            )?
        {
            symbols.extend(unit_symbols);
        }
        Ok(symbols)
    }

    /// `imported` with what the specializations of parameterized interfaces
    /// that earlier analyses named give a scope.
    pub(super) fn with_interface_specializations(
        session: &mut Session,
        mut imported: Arc<scope::ScopeSymbols>,
    ) -> Arc<scope::ScopeSymbols> {
        // The specializations of parameterized interfaces that earlier
        // analyses named reach their instances from this scope too (25.9).
        let specialized =
            virtual_interfaces::specialization_signals(session, imported.state_signals.iter());
        if !specialized.is_empty() {
            Arc::make_mut(&mut imported)
                .state_signals
                .extend(specialized);
        }
        // So do the subroutines that call their tasks and functions.
        virtual_interface_calls::import_specializations(session, &mut imported);
        imported
    }

    pub(super) fn from_selected_scope_once(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        override_module_name: &str,
        parameter_overrides: &HashMap<String, ConstExpr>,
        interfaces: &InterfaceLookup<'_>,
        imported: Arc<scope::ScopeSymbols>,
        export_symbols: bool,
        header_ports: Option<&port_owners::Selection<'_>>,
        revision: u64,
    ) -> Result<Self, AnalyzerError> {
        // The scope makes its class specializations until its class methods
        // have signatures.
        session.class_specializations_frozen = false;
        let unit = syntax_tree.scope_handle().unit(syntax_tree.declarations());
        let is_package = unit.is_none_or(|unit| unit.kind == celox_sv_syntax::UnitKind::Package);
        let exports = if is_package || export_symbols {
            Exports::All
        } else if session.foreign.has_templates() {
            Exports::ClassArguments
        } else {
            Exports::None
        };
        let name = unit.map_or_else(
            || packages::UNIT.to_string(),
            |unit| instances::normalize_identifier(&unit.name.spelling),
        );
        let empty_parameter_overrides = HashMap::default();
        let applicable_parameter_overrides = if name == override_module_name
            || unit.is_some_and(|unit| syntax_tree.module_key(unit) == override_module_name)
        {
            parameter_overrides
        } else {
            &empty_parameter_overrides
        };
        let imported = Self::with_interface_specializations(session, imported);
        let specialization =
            syntax_tree.child(syntax_tree.syntax_tree, applicable_parameter_overrides);
        let specialization = specialization.importing(imported.clone());
        let syntax_tree = &specialization;
        // The collectors below each elaborate the same generate scopes.
        let previous = generate::memoize(syntax_tree, session);
        let covergroup_scope = session.covergroup_scope.clone();
        let saved_parameter_literals = std::mem::take(&mut session.scope_parameter_literals);
        let saved_constant_types = std::mem::take(&mut session.scope_constant_types);
        let module = (|session: &mut Session| -> Result<Self, AnalyzerError> {
            let mut scope =
                ScopeElaboration::new(syntax_tree, name, interfaces, exports, header_ports);
            let parameterized = scope.constants(syntax_tree, session)?;
            let syntax_tree = &parameterized;
            scope.reject_ignored_constructs(syntax_tree, session)?;
            scope.elaboration_tasks_early(syntax_tree, session)?;
            scope.ports_and_signals(syntax_tree, session)?;
            let block_statics = procedural::locals::block_statics(
                syntax_tree,
                session,
                &scope.const_env,
                &scope.type_aliases,
                &mut scope.signals,
            )?;
            scope.declared_shapes(syntax_tree, session);
            let implicit_nets = scope.implicit_port_nets(syntax_tree)?;
            if !implicit_nets.is_empty() {
                scope.declared_shapes(syntax_tree, session);
            }
            scope.packed_dimensions.block_statics = Arc::new(block_statics);
            scope.subroutine_arguments(syntax_tree, session)?;
            let (array_initial_processes, packed_pattern_values) =
                scope.array_parameter_values(syntax_tree, session)?;
            scope.elaboration_tasks_late(syntax_tree, session)?;
            scope.instances(syntax_tree, session)?;
            scope.functions(syntax_tree, session, packed_pattern_values)?;
            // The specializations other scopes ask of the package's class
            // templates lower their methods in its scope as it is here (see
            // `Module::of_specializations`), of the last pass: a pass that
            // made specializations is made again.
            let owner_key = classes::foreign::owner_key(&scope.name, syntax_tree.syntax_tree);
            if scope.is_package
                && session.foreign.owns(&owner_key)
                && session.foreign_arguments.is_empty()
                && !scope.imported.declarations_only
                && session.foreign.revision() == revision
            {
                let snapshot = scope.snapshot(syntax_tree);
                session.foreign.keep_scope(&owner_key, snapshot);
            }
            let inline_randomizations = scope.bodies(
                syntax_tree,
                session,
                array_initial_processes,
                None,
                &implicit_nets,
            )?;
            scope.after_bodies(syntax_tree, session, inline_randomizations)
        })(session);
        generate::restore(session, previous);
        session.covergroup_scope = covergroup_scope;
        session.scope_parameter_literals = saved_parameter_literals;
        session.scope_constant_types = saved_constant_types;
        module
    }

    /// The module of the specializations `classes` of the class templates
    /// of the package whose scope `snapshot` holds, as its analysis would
    /// lower them with the requests for them (IEEE 1800-2023 8.25): their
    /// methods, with the statics they keep and the initializers of those, in
    /// the package's scope with `imported` and the signatures
    /// `signatures` of their methods, which `classes::foreign::declare`
    /// made. The scope's own subroutines and processes are left out.
    pub(in crate::ast) fn of_specializations(
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        snapshot: &ScopeSnapshot,
        imported: Arc<scope::ScopeSymbols>,
        signatures: &scope::ScopeSymbols,
        classes: &HashSet<String>,
    ) -> Result<Self, AnalyzerError> {
        let symbols = Self::with_specializations(syntax_tree, session, &imported)?;
        let imported = Self::with_interface_specializations(session, Arc::new(symbols));
        let no_overrides = HashMap::default();
        let specialization = syntax_tree
            .child(syntax_tree.syntax_tree, &no_overrides)
            .importing(imported.clone());
        let parameterized = specialization.with_functions(snapshot.context_functions.clone());
        let syntax_tree = &parameterized;
        let previous = generate::memoize(syntax_tree, session);
        let covergroup_scope = session.covergroup_scope.clone();
        let saved_parameter_literals = std::mem::replace(
            &mut session.scope_parameter_literals,
            snapshot.parameter_literals.clone(),
        );
        let saved_constant_types = std::mem::replace(
            &mut session.scope_constant_types,
            snapshot.packed_dimensions.constant_types.clone(),
        );
        let no_interfaces = ModuleInterfaces::default();
        let interfaces = InterfaceLookup {
            configured: None,
            local: &no_interfaces,
            extra: &no_interfaces,
        };
        // The methods are lowered with the specializations made.
        session.class_specializations_frozen = true;
        let module = (|session: &mut Session| -> Result<Self, AnalyzerError> {
            let mut scope = snapshot.scope(&imported, &interfaces, &no_overrides);
            scope
                .subroutine_params
                .extend(signatures.subroutine_params.clone());
            scope
                .subroutine_shapes
                .extend(signatures.subroutine_shapes.clone());
            scope
                .packed_dimensions
                .function_return_types
                .extend(signatures.function_return_types.clone());
            // What the scope binds of the symbols it imports, as its
            // declarations would with these imports: the signatures of the
            // methods of the classes the requesters hand over among them.
            for (name, params) in &imported.subroutine_params {
                scope
                    .subroutine_params
                    .entry(name.clone())
                    .or_insert_with(|| params.clone());
            }
            for (name, shapes) in &imported.subroutine_shapes {
                scope
                    .subroutine_shapes
                    .entry(name.clone())
                    .or_insert_with(|| shapes.clone());
            }
            for directions in [
                &mut scope.subroutine_directions,
                &mut scope.signature_directions,
            ] {
                let directions = Arc::make_mut(directions);
                for (name, imported) in imported.subroutine_directions.iter() {
                    directions
                        .entry(name.clone())
                        .or_insert_with(|| imported.clone());
                }
                for subroutine in &imported.subroutines {
                    directions
                        .entry(subroutine.name.clone())
                        .or_insert_with(|| {
                            subroutine
                                .params
                                .iter()
                                .map(|param| param.direction)
                                .collect()
                        });
                }
            }
            for (name, metadata) in &imported.function_return_types {
                scope
                    .packed_dimensions
                    .function_return_types
                    .entry(name.clone())
                    .or_insert_with(|| metadata.clone());
            }
            for (name, binding) in &imported.constant_types {
                scope
                    .packed_dimensions
                    .constant_types
                    .entry(name.clone())
                    .or_insert_with(|| binding.clone());
            }
            // The static properties of the specializations are variables of
            // the package (IEEE 1800-2023 8.9).
            let known: HashSet<String> = scope
                .signals
                .iter()
                .map(|signal| signal.name.clone())
                .collect();
            let own = scope.name.clone();
            scope.signals.extend(
                signatures
                    .state_signals
                    .iter()
                    .filter(|signal| !known.contains(&signal.name))
                    .map(|signal| {
                        let mut signal = signal.clone();
                        if signal
                            .package_variable
                            .as_ref()
                            .is_some_and(|(package, _)| *package == own)
                        {
                            signal.package_variable = None;
                        }
                        signal
                    }),
            );
            for directions in [
                &mut scope.subroutine_directions,
                &mut scope.signature_directions,
            ] {
                Arc::make_mut(directions).extend(
                    signatures
                        .subroutine_directions
                        .iter()
                        .map(|(name, directions)| (name.clone(), directions.clone())),
                );
            }
            scope.packed_dimensions.subroutine_param_names =
                Arc::new(scope.subroutine_params.clone());
            scope.packed_dimensions.subroutine_param_shapes =
                Arc::new(scope.subroutine_shapes.clone());
            scope.packed_dimensions.subroutine_directions = scope.subroutine_directions.clone();
            let inline_randomizations =
                scope.bodies(syntax_tree, session, Vec::new(), Some(classes), &[])?;
            scope.after_bodies(syntax_tree, session, inline_randomizations)
        })(session);
        generate::restore(session, previous);
        session.covergroup_scope = covergroup_scope;
        session.scope_parameter_literals = saved_parameter_literals;
        session.scope_constant_types = saved_constant_types;
        module
    }
}

/// What the analysis of a package that declares class templates knew of its
/// scope once its declarations were bound, before its bodies, in which the
/// specializations other scopes ask of its templates lower their methods
/// (see [`Module::of_specializations`]).
#[derive(Clone)]
pub(in crate::ast) struct ScopeSnapshot {
    name: String,
    /// The imports of the analysis that named the package's own items by
    /// their qualified names, without the context of the package, where a
    /// local hides them (see `packages::analyze_package`): the package's own
    /// items among them. `None` in the package's context.
    qualified: Option<Arc<scope::ScopeSymbols>>,
    context_functions: const_functions::ConstantFunctions,
    type_aliases: SharedAliases,
    parameters: Vec<Parameter>,
    const_env: SharedEnv,
    enum_constants: EnumMemberConstants,
    enum_literals: crate::ir::EnumLiterals,
    declaration_subroutines: Vec<crate::ir::Subroutine>,
    array_parameters: Vec<array_parameters::ArrayParameter>,
    generated_parameters: crate::ir::GeneratedParameterLiterals,
    ports: Vec<Port>,
    signals: Vec<Signal>,
    packed_dimensions: PackedDimensions,
    subroutine_params: HashMap<String, Vec<String>>,
    subroutine_shapes: HashMap<String, Arc<Vec<VariableDimensions>>>,
    subroutine_directions: Arc<lifetimes::Directions>,
    signature_directions: Arc<lifetimes::Directions>,
    dpi_items: Arc<[generate::Item]>,
    dpi_imports: Vec<crate::ir::DpiImport>,
    instances: Vec<Instance>,
    parameter_values: HashMap<String, Expr>,
    parameter_literals: SharedMap<Expr>,
    functions: HashMap<String, Function>,
}

impl std::fmt::Debug for ScopeSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScopeSnapshot")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl ScopeSnapshot {
    /// See [`Self::qualified`].
    pub(in crate::ast) fn qualified(&self) -> Option<&Arc<scope::ScopeSymbols>> {
        self.qualified.as_ref()
    }

    /// The dimensions and tables of the scope's declarations.
    pub(in crate::ast) fn packed_dimensions(&self) -> &PackedDimensions {
        &self.packed_dimensions
    }

    /// The scope it holds, in a pass with `imported`, before its bodies.
    fn scope<'a>(
        &self,
        imported: &'a scope::ScopeSymbols,
        interfaces: &'a InterfaceLookup<'a>,
        no_overrides: &'a HashMap<String, ConstExpr>,
    ) -> ScopeElaboration<'a> {
        ScopeElaboration {
            name: self.name.clone(),
            program: false,
            unconnected_drive: celox_sv_syntax::UnconnectedDrive::None,
            is_package: true,
            exports: Exports::All,
            applicable_parameter_overrides: no_overrides,
            interfaces,
            imported,
            header_ports: None,
            type_aliases: self.type_aliases.clone(),
            parameters: self.parameters.clone(),
            const_env: self.const_env.clone(),
            enum_constants: self.enum_constants.clone(),
            enum_literals: self.enum_literals.clone(),
            declaration_subroutines: self.declaration_subroutines.clone(),
            array_parameters: self.array_parameters.clone(),
            generated_parameters: self.generated_parameters.clone(),
            ports: self.ports.clone(),
            signals: self.signals.clone(),
            packed_dimensions: self.packed_dimensions.clone(),
            subroutine_params: self.subroutine_params.clone(),
            subroutine_shapes: self.subroutine_shapes.clone(),
            subroutine_directions: self.subroutine_directions.clone(),
            signature_directions: self.signature_directions.clone(),
            dpi_items: self.dpi_items.clone(),
            dpi_imports: self.dpi_imports.clone(),
            instances: self.instances.clone(),
            parameter_values: self.parameter_values.clone(),
            parameter_literals: self.parameter_literals.clone(),
            functions: self.functions.clone(),
            locals: Vec::new(),
            imported_locals: Vec::new(),
            imported_subroutines: Vec::new(),
            subroutines: Vec::new(),
            comb_processes: Vec::new(),
            ff_processes: Vec::new(),
            initial_processes: Vec::new(),
            assertion_callees: Vec::new(),
            elaboration_messages: Vec::new(),
            elaboration_errors: Vec::new(),
            deferred_elaboration_tasks: Vec::new(),
        }
    }
}

impl ScopeElaboration<'_> {
    /// What the scope holds once its declarations are bound (see
    /// [`ScopeSnapshot`]); `syntax_tree` is the context its bodies bind in.
    fn snapshot(&self, syntax_tree: &AnalysisContext<'_>) -> ScopeSnapshot {
        ScopeSnapshot {
            name: self.name.clone(),
            qualified: syntax_tree
                .package
                .is_none()
                .then(|| Arc::new(self.imported.clone())),
            context_functions: syntax_tree.functions.clone(),
            type_aliases: self.type_aliases.clone(),
            parameters: self.parameters.clone(),
            const_env: self.const_env.clone(),
            enum_constants: self.enum_constants.clone(),
            enum_literals: self.enum_literals.clone(),
            declaration_subroutines: self.declaration_subroutines.clone(),
            array_parameters: self.array_parameters.clone(),
            generated_parameters: self.generated_parameters.clone(),
            ports: self.ports.clone(),
            signals: self.signals.clone(),
            packed_dimensions: self.packed_dimensions.clone(),
            subroutine_params: self.subroutine_params.clone(),
            subroutine_shapes: self.subroutine_shapes.clone(),
            subroutine_directions: self.subroutine_directions.clone(),
            signature_directions: self.signature_directions.clone(),
            dpi_items: self.dpi_items.clone(),
            dpi_imports: self.dpi_imports.clone(),
            instances: self.instances.clone(),
            parameter_values: self.parameter_values.clone(),
            parameter_literals: self.parameter_literals.clone(),
            functions: self.functions.clone(),
        }
    }

    /// The phases after [`Self::bodies`], which return the module.
    fn after_bodies(
        mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
        inline_randomizations: Vec<classes::constraints::InlineRequest>,
    ) -> Result<Module, AnalyzerError> {
        self.rename_imported_calls();
        self.hoist_call_actuals();
        // Before the bodies are checked, as they would be over the
        // classes the dispatchers reach.
        self.complete_dispatchers(syntax_tree, session);
        // What checks the calls and the bodies of the subroutines of
        // covergroups reports in the terms of the covergroups.
        self.validate_bodies(session).map_err(|error| {
            crate::ast::covergroups::in_covergroup_terms(error, &session.covergroup_names)
        })?;
        self.reject_package_samplers()?;
        self.reject_procedural_net_assignments()?;
        let symbols = self.symbols(syntax_tree, session, inline_randomizations);
        self.drop_unreached_covergroup_subroutines();
        let imported_parameters = self.lower_imported()?;
        self.prune_symbolic_functions(syntax_tree);
        Ok(self.finish(syntax_tree, session, symbols, imported_parameters))
    }
}

/// The declared dimensions of `parameters` and of the package parameters a
/// scope imports, so that selects use their declared ranges.
pub(super) fn parameter_packed_dimensions_with_imported(
    parameters: &[Parameter],
    imported: &scope::ScopeSymbols,
) -> VariablePackedDimensions {
    let mut dimensions = parameter_packed_dimensions(&imported.parameters);
    // A local scalar or implicitly typed parameter also shadows an imported
    // packed parameter, even though it contributes no explicit packed ranges.
    for parameter in parameters {
        dimensions.remove(parameter.name());
    }
    dimensions.extend(parameter_packed_dimensions(parameters));
    dimensions
}

/// The literal values of `parameters`, and of the package parameters and
/// enum members a scope imports.
pub(super) fn parameter_value_env_with_imported(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    parameters: &[Parameter],
    const_env: &ConstEnv,
    imported: &scope::ScopeSymbols,
) -> HashMap<String, Expr> {
    let mut values = parameter_value_env(tree, session, parameters, const_env);
    let local_names: HashSet<_> = parameters.iter().map(Parameter::name).collect();
    for (name, value) in &imported.parameter_values {
        if !local_names.contains(name.as_str()) {
            values.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }
    values
}

/// The outermost generate scope of a scoped name such as `g.x` or `g[0].x`,
/// or `None` for a name declared directly in the module. An escaped scope
/// component ends at its terminating space.
pub(super) fn generate_scope_head(name: &str) -> Option<&str> {
    let end = if name.starts_with('\\') {
        name.find(' ')? + 1
    } else {
        name.find(['.', '['])?
    };
    Some(&name[..end])
}
