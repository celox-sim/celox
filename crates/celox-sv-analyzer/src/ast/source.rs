//! Analysis of the modules of one source.

use super::*;

impl HierarchicalSignal {
    /// Bind event handles in the referencing scope's type table so that an
    /// event control waits for a trigger (IEEE 1800-2023 15.5.2). Watching
    /// the handle bits would wake the process on handle initialization.
    pub(super) fn bound_type(&self, table: &mut semantic_types::TyTable) -> Type {
        if events::is_event(&self.r#type) {
            classes::handle(table, events::CLASS)
        } else if self.r#type.is_container() && self.r#type.binding.get(table).is_none() {
            // The hierarchy has resolved the bounds and identified the
            // declaring instance of the key and element enumerations. Keep
            // that new binding also for readers of the container alone.
            let mut ty =
                semantic_types::bound_builtin(table, &Default::default(), self.r#type.clone());
            if let Some(container) = ty.kept_container.declaration_mut() {
                container.binding = ty.binding.clone();
            }
            ty
        } else {
            self.r#type.clone()
        }
    }
}

impl Source {
    pub(crate) fn from_syntax(syntax_tree: &SyntaxTree) -> Result<Self, AnalyzerError> {
        Self::from_syntax_with_module_parameter_overrides(syntax_tree, "", &ConstEnv::default())
    }

    pub(crate) fn from_syntax_with_module_parameter_overrides(
        syntax_tree: &SyntaxTree,
        module_name: &str,
        parameter_overrides: &ConstEnv,
    ) -> Result<Self, AnalyzerError> {
        let packages = packages::Packages::analyze(&[(syntax_tree, Path::new(""))])?;
        // An illegal compilation unit is an error also where no module uses
        // it (IEEE 1800-2023 3.12.1).
        if let Some(error) = packages.compilation_unit_illegality() {
            return Err(error.clone());
        }
        let session = &mut Session::with_packages(&packages, &mut packages.design());
        let context = AnalysisContext::unspecialized(syntax_tree);
        let syntax_tree = &context;
        let parameter_overrides = parameter_overrides
            .iter()
            .map(|(name, value)| (name.clone(), const_expr_from_i128(*value)))
            .collect();
        let interfaces = Self::module_interfaces_from_syntax(syntax_tree)?;
        let timed = AnalysisContext {
            timescale: timescales::for_tree(packages.timescales.clone(), syntax_tree)?,
            ..syntax_tree.clone()
        };
        let syntax_tree = &timed;
        let mut modules = Vec::new();
        let time_scopes = timescales::time_only_modules(syntax_tree.declarations())?;
        for handle in syntax_tree.root_scopes()? {
            let scoped = syntax_tree.scoped(handle)?;
            let scoped_context = timed.child(&scoped, &parameter_overrides);
            let syntax_tree = &scoped_context;
            let unit = syntax_tree.root_unit()?;
            if !unit.kind.is_module_like() || time_scopes.contains(&unit.tokens.start) {
                continue;
            }
            match unit.port_style {
                celox_sv_syntax::PortStyle::Ansi => {
                    let imported = imports::imported_symbols(
                        syntax_tree,
                        &packages,
                        packages.unit(Path::new("")),
                    )?;
                    modules.push(
                        Module::from_scope_with_parameter_overrides(
                            syntax_tree,
                            session,
                            module_name,
                            &parameter_overrides,
                            &InterfaceLookup {
                                configured: None,
                                local: &interfaces,
                                extra: &ModuleInterfaces::default(),
                            },
                            Arc::new(imported),
                        )
                        .map_err(|error| error.with_warnings(session.diagnostics.clone()))?,
                    );
                }
                celox_sv_syntax::PortStyle::NonAnsi => {
                    return Err(AnalyzerError::Unsupported(
                        "non-ANSI port expressions".to_string(),
                    ));
                }
                _ => {}
            }
        }

        Ok(Self {
            modules,
            diagnostics: session.diagnostics.clone(),
            types: std::mem::take(&mut session.types),
            published: std::mem::take(&mut session.published),
        })
    }

    pub(crate) fn from_syntax_module_with_parameter_overrides(
        syntax_tree: &SyntaxTree,
        module_name: &str,
        parameter_overrides: &ConstEnv,
    ) -> Result<Self, AnalyzerError> {
        let parameter_overrides = parameter_overrides
            .iter()
            .map(|(name, value)| (name.clone(), const_expr_from_i128(*value)))
            .collect();
        Self::from_syntax_module_with_parameter_expr_overrides(
            syntax_tree,
            module_name,
            &parameter_overrides,
            &ModuleInterfaces::default(),
        )
    }

    /// `extra_interfaces` describes modules declared in other sources; the
    /// modules of `syntax_tree` are always known.
    pub(crate) fn from_syntax_module_with_parameter_expr_overrides(
        syntax_tree: &SyntaxTree,
        module_name: &str,
        parameter_overrides: &HashMap<String, ConstExpr>,
        extra_interfaces: &ModuleInterfaces,
    ) -> Result<Self, AnalyzerError> {
        let index = module_index::ModuleIndex::new(syntax_tree)?;
        let packages = packages::Packages::analyze(&[(syntax_tree, Path::new(""))])?;
        // An illegal compilation unit is an error also where no module uses
        // it (IEEE 1800-2023 3.12.1).
        if let Some(error) = packages.compilation_unit_illegality() {
            return Err(error.clone());
        }
        Self::from_indexed_syntax_module(
            syntax_tree,
            Path::new(""),
            &index,
            module_name,
            ModuleParameterBindings {
                enclosing: None,
                declarations_only: false,
                values: parameter_overrides,
                types: &[],
                patterns: &[],
                hierarchy: ResolvedHierarchy::default(),
                access: HierarchicalAccess::default(),
            },
            extra_interfaces,
            &packages,
            &mut packages.design(),
        )
    }

    /// `packages` are the packages the module may use, from any source, and
    /// the compilation units of the sources; `path` names the source of
    /// `syntax_tree`.
    pub(crate) fn from_indexed_syntax_module(
        syntax_tree: &SyntaxTree,
        path: &Path,
        index: &module_index::ModuleIndex,
        module_name: &str,
        bindings: ModuleParameterBindings<'_>,
        extra_interfaces: &ModuleInterfaces,
        packages: &packages::Packages,
        design: &mut packages::Design,
    ) -> Result<Self, AnalyzerError> {
        // The specializations that the packages and earlier analyses named
        // have their subroutines before the analysis starts.
        virtual_interface_calls::specializations(packages, design)?;
        loop {
            let mut session = Session::with_packages(packages, design);
            // A type argument of the module is a type of the analysis, whether
            // or not a source names it: interning it interns the types it is
            // made of, a chandle element of a container included.
            session.scope = Some(analysis_scope(
                packages
                    .configured_module_name(module_name)
                    .unwrap_or(module_name),
                bindings.values,
                bindings.types,
                bindings.patterns,
                bindings.enclosing,
                &mut session.types,
            ));
            let source = Self::from_indexed_syntax_module_in(
                syntax_tree,
                path,
                index,
                module_name,
                bindings,
                extra_interfaces,
                packages,
                &mut session,
            );
            session.restore(design);
            // The analysis moved the design's types into its source, which
            // publishes its IR with them (see [`Publication`]): the
            // subroutines below, and an analysis repeated in place of this
            // one, are bound in them too.
            let mut source = source;
            if let Ok(source) = &mut source {
                design.types = std::mem::take(&mut source.types);
            }
            // An analysis that named a specialization of a parameterized
            // interface with tasks or functions is repeated with the
            // subroutines that call them through virtual interfaces (25.9).
            if !virtual_interface_calls::specializations(packages, design)? {
                if let Ok(source) = &mut source {
                    source.types = std::mem::take(&mut design.types);
                }
                return source;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_indexed_syntax_module_in(
        syntax_tree: &SyntaxTree,
        path: &Path,
        index: &module_index::ModuleIndex,
        module_name: &str,
        bindings: ModuleParameterBindings<'_>,
        extra_interfaces: &ModuleInterfaces,
        packages: &packages::Packages,
        session: &mut Session,
    ) -> Result<Self, AnalyzerError> {
        let context = AnalysisContext::unspecialized(syntax_tree);
        let syntax_tree = &context;
        let timed = AnalysisContext {
            timescale: timescales::for_module(
                packages.timescales.clone(),
                syntax_tree,
                packages
                    .configured_module_name(module_name)
                    .map(|_| module_name),
            )?,
            ..syntax_tree.clone()
        };
        let interfaces = InterfaceLookup {
            configured: Some((&packages.interface_plan, module_name)),
            local: &index.interfaces,
            extra: extra_interfaces,
        };
        let mut modules = Vec::new();
        let interface_plan = packages.interface_plan.modules.get(module_name);
        let original_name = interface_plan.map_or(module_name, |plan| plan.original.as_str());
        for scope_tree in index.scopes(original_name) {
            let scope_context = timed.child(scope_tree, bindings.values);
            let syntax_tree = &scope_context;
            match syntax_tree.root_unit()?.port_style {
                celox_sv_syntax::PortStyle::Ansi => {
                    let mut imported = imports::resolve_nested_imports(
                        syntax_tree,
                        packages,
                        packages.unit(path),
                        bindings.enclosing,
                    )?
                    .symbols;
                    imported.declarations_only = bindings.declarations_only;
                    imported.type_parameter_bindings =
                        type_parameters::bind(syntax_tree, bindings.types, interface_plan)?;
                    imported.pattern_parameter_bindings =
                        type_parameters::bind_patterns(syntax_tree, bindings.patterns)?;
                    // A hierarchical name reads and writes the local signal
                    // bound to the other instance's object.
                    imported.external_forces = bindings.hierarchy.forced.to_vec();
                    imported
                        .local_calls
                        .extend(bindings.hierarchy.local_calls.iter().cloned());
                    let read_only: HashSet<_> = bindings.access.read_only.iter().copied().collect();
                    for signal in bindings.hierarchy.objects.signals {
                        // A parameter of another instance is read as its
                        // value (23.6).
                        if let Some(literal) = &signal.constant {
                            for path in &signal.paths {
                                imported
                                    .hierarchical_constants
                                    .insert(path.clone(), (literal.clone(), signal.r#type.clone()));
                            }
                            continue;
                        }
                        // A name of the body of an interface instance binds
                        // there; the module holds the signal of an object
                        // of another instance it denotes.
                        if let Some(handle) = &signal.interface_instance {
                            imported
                                .outward_names
                                .entry(handle.clone())
                                .or_default()
                                .push(signal.clone());
                            if !signal.local {
                                imported.state_signals.push(Signal {
                                    is_const: read_only.contains(signal.name.as_str()),
                                    name: signal.name.clone(),
                                    r#type: signal.bound_type(&mut session.types),
                                    is_net: signal.is_net,
                                    unresolved_net: false,
                                    net_resolution: NetResolution::Wire,
                                    net_drive: NetDrive::None,
                                    net_kind: NetKind::Wire,
                                    package_variable: None,
                                    hierarchical: Some(format!(
                                        "{handle}.{}",
                                        signal.paths.first().map_or("", String::as_str)
                                    )),
                                    shared_process_control: false,
                                    clocking_input: None,
                                    force_control: None,
                                    site: None,
                                });
                            }
                            continue;
                        }
                        for path in &signal.paths {
                            imported
                                .interface_members
                                .insert(path.clone(), signal.name.clone());
                        }
                        if signal.local {
                            imported.local_aliases.extend(signal.paths.iter().cloned());
                            continue;
                        }
                        if let Some(local) = &signal.aliased {
                            imported
                                .instance_aliases
                                .0
                                .push((signal.name.clone(), local.clone()));
                        }
                        imported.state_signals.push(Signal {
                            is_const: read_only.contains(signal.name.as_str()),
                            name: signal.name.clone(),
                            r#type: signal.bound_type(&mut session.types),
                            is_net: signal.is_net,
                            unresolved_net: false,
                            net_resolution: NetResolution::Wire,
                            net_drive: NetDrive::None,
                            net_kind: NetKind::Wire,
                            package_variable: None,
                            hierarchical: signal.paths.first().cloned(),
                            shared_process_control: false,
                            clocking_input: None,
                            force_control: None,
                            site: None,
                        });
                    }
                    // A hierarchical name calls the subroutine of the other
                    // instance as the module's subroutine of its name, which
                    // the caller supplies; the calls bind by its signature.
                    imported
                        .hierarchical_dpi
                        .extend_from_slice(bindings.hierarchy.objects.dpi_imports);
                    for subroutine in bindings.hierarchy.objects.subroutines {
                        let formals = subroutine
                            .formals
                            .iter()
                            .map(|formal| FunctionArgumentMetadata {
                                name: formal.name.clone(),
                                direction: formal.direction,
                                has_default: formal.has_default,
                            })
                            .collect();
                        if !subroutine.is_task {
                            imported.function_return_types.insert(
                                subroutine.name.clone(),
                                FunctionReturnMetadata::from_type(
                                    syntax_tree,
                                    session,
                                    subroutine.result.as_ref(),
                                    formals,
                                    &PackedDimensions::default(),
                                ),
                            );
                        }
                        imported.subroutine_params.insert(
                            subroutine.name.clone(),
                            subroutine
                                .formals
                                .iter()
                                .map(|formal| formal.name.clone())
                                .collect(),
                        );
                        imported.subroutine_shapes.insert(
                            subroutine.name.clone(),
                            Arc::new(
                                subroutine
                                    .formals
                                    .iter()
                                    .map(|formal| {
                                        let mut shape =
                                            procedural::dimensions_from_type(&formal.r#type);
                                        shape.dpi = formal.dpi;
                                        shape
                                    })
                                    .collect(),
                            ),
                        );
                        imported.hierarchical_subroutines.push(subroutine.clone());
                    }
                    if let Some(mut module) = interface_binding::analyze_module(
                        syntax_tree,
                        session,
                        path,
                        packages,
                        interface_binding::Bindings {
                            values: bindings.values,
                            types: bindings.types,
                            export_symbols: false,
                            plan: interface_plan,
                        },
                        &interfaces,
                        imported.clone(),
                    )
                    .map_err(|error| error.with_warnings(session.diagnostics.clone()))?
                    {
                        module.name = module_name.to_string();
                        modules.push(module);
                        continue;
                    }
                    let mut module = Module::from_scope_with_parameter_overrides(
                        syntax_tree,
                        session,
                        original_name,
                        bindings.values,
                        &interfaces,
                        Arc::new(imported),
                    )
                    .map_err(|error| error.with_warnings(session.diagnostics.clone()))?;
                    module.name = module_name.to_string();
                    modules.push(module);
                }
                celox_sv_syntax::PortStyle::NonAnsi
                    if syntax_tree.root_name()? == original_name =>
                {
                    return Err(AnalyzerError::Unsupported(
                        "non-ANSI port expressions".to_string(),
                    ));
                }
                _ => {}
            }
        }
        Ok(Self {
            modules,
            diagnostics: session.diagnostics.clone(),
            types: std::mem::take(&mut session.types),
            published: std::mem::take(&mut session.published),
        })
    }

    pub(crate) fn module_names_from_syntax(
        syntax_tree: &SyntaxTree,
    ) -> Result<Vec<String>, AnalyzerError> {
        let mut names = Vec::new();
        for handle in syntax_tree.root_scopes()? {
            let scoped = syntax_tree.scoped(handle)?;
            let syntax_tree = &scoped;
            let unit = syntax_tree.root_unit()?;
            if unit.kind.is_module_like() && unit.port_style != celox_sv_syntax::PortStyle::Wildcard
            {
                names.push(syntax_tree.root_name()?);
            }
        }
        Ok(names)
    }

    /// The positional interface of every ANSI module declared in `syntax_tree`.
    pub(crate) fn module_interfaces_from_syntax(
        syntax_tree: &SyntaxTree,
    ) -> Result<ModuleInterfaces, AnalyzerError> {
        let mut interfaces = ModuleInterfaces::default();
        for handle in syntax_tree.root_scopes()? {
            let scoped = syntax_tree.scoped(handle)?;
            let syntax_tree = &scoped;
            let unit = syntax_tree.root_unit()?;
            if unit.kind.is_module_like() && unit.port_style == celox_sv_syntax::PortStyle::Ansi {
                let name = syntax_tree.root_name()?;
                let context = AnalysisContext::unspecialized(syntax_tree);
                interfaces.insert(name, module_interface_from_scope(&context)?);
            }
        }
        Ok(interfaces)
    }

    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// The modules, to publish them as IR, with the types of the analysis.
    pub(crate) fn into_publication(self) -> (Vec<Module>, Publication) {
        (self.modules, Publication(self.types, self.published))
    }

    pub(crate) fn warnings(&self) -> Vec<warnings::AnalyzerWarning> {
        let mut warnings = self.diagnostics.clone();
        // A program's functions run in its threads, where `$exit` applies.
        for module in self.modules.iter().filter(|module| !module.program) {
            warnings::append(&mut warnings, module.constant_functions.warnings());
        }
        warnings
    }
}

/// The elaborated scope of an analysis of module or interface `module_name` with
/// its parameter bindings, whose type arguments it interns in `table`: instances with
/// the same parameter values and type arguments share one analysis, and so
/// the types it declares (IEEE 1800-2023 6.22 makes them types of each
/// instance; see the design notes). A type argument is told by its semantic
/// type, which names its declaration, and the bindings by their names, in
/// whatever order the instance gives them. Hierarchical signals do not
/// change a type, so they do not tell scopes apart.
pub(super) fn analysis_scope(
    module_name: &str,
    values: &HashMap<String, ConstExpr>,
    type_arguments: &[(String, Type)],
    patterns: &[(String, BoundPattern)],
    enclosing: Option<&EnclosingScope>,
    table: &mut semantic_types::TyTable,
) -> Arc<str> {
    use std::hash::{Hash, Hasher};
    let mut hasher = fxhash::FxHasher::default();
    let mut values = values.iter().collect::<Vec<_>>();
    values.sort_by(|left, right| left.0.cmp(right.0));
    values.hash(&mut hasher);
    let mut types = type_arguments
        .iter()
        .map(|(name, ty)| {
            let id = semantic_types::of_type(
                table,
                &const_functions::ConstantFunctions::default(),
                ty,
                &ConstEnv::default(),
            );
            // A type without a semantic type yet is told by its fields.
            (name, id.ok_or(ty))
        })
        .collect::<Vec<_>>();
    types.sort_by(|left, right| left.0.cmp(right.0));
    types.hash(&mut hasher);
    let mut patterns = patterns.iter().collect::<Vec<_>>();
    patterns.sort_by(|left, right| left.0.cmp(&right.0));
    patterns.hash(&mut hasher);
    let enclosing = enclosing.map(|scope| {
        let mut outer = fxhash::FxHasher::default();
        scope.hash(&mut outer);
        let key = outer.finish();
        key.hash(&mut hasher);
        key
    });
    let scope: Arc<str> = format!("{module_name}#{:016x}", hasher.finish()).into();
    // Specialization names write the scope by the values it hashes, which
    // are the same in every run (see `TyTable::declaration_key`).
    if !table.records_analysis_scope(&scope) {
        let values = values
            .iter()
            .map(|(name, value)| format!("{name}={}", canonical_text::const_expr(value)));
        let types = type_arguments
            .iter()
            .map(|(name, ty)| {
                let ty = classes::specializations::spelling(
                    ty,
                    table,
                    &const_functions::ConstantFunctions::default(),
                    &ConstEnv::default(),
                );
                (name.clone(), format!("{name}=type({ty})"))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let patterns = patterns
            .iter()
            .map(|(name, pattern)| format!("{name}={}", pattern.canonical(table)))
            .collect::<Vec<_>>();
        let arguments = values
            .chain(types.into_values())
            .chain(patterns)
            .chain(enclosing.map(|key| format!("enclosing={key:016x}")))
            .collect::<Vec<_>>();
        let text = format!("{module_name}#({})", arguments.join(","));
        table.record_analysis_scope(scope.clone(), text);
    }
    scope
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    /// The scope of an analysis of `Leaf` with `values` and `types`.
    fn scope_with(
        table: &mut semantic_types::TyTable,
        values: &[(&str, &str)],
        types: &[(String, Type)],
    ) -> Arc<str> {
        let values = values
            .iter()
            .map(|(name, value)| (name.to_string(), ConstExpr::Literal(value.to_string())))
            .collect::<HashMap<_, _>>();
        analysis_scope("Leaf", &values, types, &[], None, table)
    }

    /// `logic [1:0]` as an enumeration declared by typedef `name`.
    fn enumeration(name: &str) -> Type {
        let mut ty = Type::new(TypeKind::Logic);
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("1".into()),
            ConstExpr::Literal("0".into()),
        ));
        let typename = type_names::TypedefName::Scope(name.into());
        ty.keep_enumeration(semantic_types::EnumBinding::new(
            semantic_types::EnumDeclaration {
                exact: None,
                name: Some(name.into()),
                named: true,
                scope: None,
                typename: Some(typename),
                domain: None,
                dims: 1,
            },
        ));
        ty
    }

    #[test]
    fn analyses_with_the_same_parameter_values_share_a_scope() {
        let table = &mut semantic_types::TyTable::default();
        let mut scope = |values: &[(&str, &str)]| scope_with(table, values, &[]);
        assert_eq!(
            scope(&[("W", "2"), ("D", "1")]),
            scope(&[("D", "1"), ("W", "2")])
        );
        assert_ne!(scope(&[("W", "2")]), scope(&[("W", "5")]));
        assert_ne!(scope(&[]), scope(&[("W", "2")]));
    }

    #[test]
    fn type_arguments_tell_scopes_apart_by_their_declarations() {
        // Two enumerations of one structure are two types (6.22.1 d), so
        // instances bound to them declare types of their own.
        let table = &mut semantic_types::TyTable::default();
        let first = enumeration("P::a_t");
        let second = enumeration("P::b_t");
        assert_eq!(*first, *second, "their shapes do not tell them apart");
        assert_ne!(first, second, "their declarations tell them apart");
        assert_ne!(
            scope_with(table, &[], &[("T".into(), first.clone())]),
            scope_with(table, &[], &[("T".into(), second)])
        );
        assert_eq!(
            scope_with(table, &[], &[("T".into(), first.clone())]),
            scope_with(table, &[], &[("T".into(), first)])
        );
    }

    #[test]
    fn named_type_arguments_share_a_scope_in_any_order() {
        let table = &mut semantic_types::TyTable::default();
        let (a, b) = (enumeration("P::a_t"), enumeration("P::b_t"));
        assert_eq!(
            scope_with(
                table,
                &[],
                &[("S".into(), a.clone()), ("T".into(), b.clone())]
            ),
            scope_with(
                table,
                &[],
                &[("T".into(), b.clone()), ("S".into(), a.clone())]
            )
        );
        assert_ne!(
            scope_with(
                table,
                &[],
                &[("S".into(), a.clone()), ("T".into(), b.clone())]
            ),
            scope_with(table, &[], &[("S".into(), b), ("T".into(), a)])
        );
    }
}

/// The types an analysis interned, which publishing its modules as IR
/// reads: a type bound during the analysis is bound in them (see
/// [`semantic_types::bind_declared`]), so the publication takes that
/// binding instead of resolving the type again.
pub(crate) struct Publication(
    pub(super) semantic_types::TyTable,
    pub(super) PublishedSubroutines,
);

/// The IR of each subroutine that several scopes share, published once:
/// the scopes that take a package's subroutines share them (see
/// `ScopeElaboration::lower_imported`), and so do the modules made of
/// them. An entry keeps its source subroutine, so no other one can take
/// its address while the entry lasts.
#[derive(Clone, Debug, Default)]
pub(crate) struct PublishedSubroutines {
    entries: HashMap<usize, (Arc<Subroutine>, Arc<crate::ir::Subroutine>)>,
}

impl PublishedSubroutines {
    /// The IR of `subroutine`: shared with the other modules that have the
    /// same one, or made for this module when no other scope has it.
    pub(crate) fn publish(&mut self, subroutine: Arc<Subroutine>) -> Arc<crate::ir::Subroutine> {
        let convert = |subroutine: Subroutine| {
            Arc::new(subroutine.map(&mut Into::into, &mut Into::into, &mut |t| t))
        };
        if Arc::strong_count(&subroutine) == 1 {
            return convert(Arc::unwrap_or_clone(subroutine));
        }
        let key = Arc::as_ptr(&subroutine) as usize;
        if let Some((known, published)) = self.entries.get(&key)
            && Arc::ptr_eq(known, &subroutine)
        {
            return published.clone();
        }
        let published = convert((*subroutine).clone());
        self.entries.insert(key, (subroutine, published.clone()));
        published
    }
}

impl Publication {
    /// A session of its own for publishing one module, which works in
    /// these types and gives them back when it is dropped.
    pub(crate) fn lend(&mut self) -> Lent<'_> {
        let session = Session {
            types: std::mem::take(&mut self.0),
            ..Session::default()
        };
        Lent {
            publication: self,
            session,
        }
    }
}

/// A session working in the types of a [`Publication`], until it is dropped.
pub(crate) struct Lent<'a> {
    publication: &'a mut Publication,
    session: Session,
}

impl Lent<'_> {
    /// The subroutines the publication shares between modules.
    pub(crate) fn published(&mut self) -> &mut PublishedSubroutines {
        &mut self.publication.1
    }
}

impl std::ops::Deref for Lent<'_> {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.session
    }
}

impl std::ops::DerefMut for Lent<'_> {
    fn deref_mut(&mut self) -> &mut Session {
        &mut self.session
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        self.publication.0 = std::mem::take(&mut self.session.types);
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn exporting_class_arguments_keeps_processes_only_on_the_module() {
        let tree = crate::source_tree::parse_source(
            "package p;
                 class C #(int N = 1);
                     static function int value(); return N; endfunction
                 endclass
             endpackage
             module M(input logic clk, a, output logic b, q);
                 import p::*;
                 int v;
                 initial v = C#(3)::value();
                 always_comb b = a;
                 always_ff @(posedge clk) q <= b;
             endmodule",
            Path::new("class-arguments.sv"),
        )
        .unwrap();
        let source = Source::from_syntax(&tree).unwrap();
        let module = source.modules().iter().find(|m| m.name() == "M").unwrap();
        let exported = module.symbols.as_ref().unwrap();
        assert!(!module.initial_processes().is_empty());
        assert!(!module.comb_processes().is_empty());
        assert!(!module.ff_processes().is_empty());
        assert!(exported.initial_processes.is_empty());
        assert!(exported.comb_processes.is_empty());
        assert!(exported.ff_processes.is_empty());
    }

    #[test]
    fn the_ir_is_published_with_the_types_of_the_analysis() {
        // A type bound during the analysis (IEEE 1800-2023 6.18) is bound in
        // the types the publication works in, so publishing reads its
        // binding instead of resolving it again; a lent session gives the
        // types back however it ends.
        let tree = crate::source_tree::parse_source(
            "module M #(parameter int W = 4); logic [W-1:0] a [2]; endmodule",
            Path::new("publication.sv"),
        )
        .unwrap();
        let source = Source::from_syntax(&tree).unwrap();
        let (modules, mut publication) = source.into_publication();
        let signal = modules[0]
            .signals()
            .iter()
            .find(|signal| signal.name() == "a")
            .unwrap();
        {
            let lent = publication.lend();
            assert!(signal.r#type().binding.get(&lent.types).is_some());
        }
        assert!(signal.r#type().binding.get(&publication.0).is_some());
    }
}
