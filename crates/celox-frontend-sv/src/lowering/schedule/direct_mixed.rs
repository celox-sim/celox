//! Direct-plan preparation and lowering for mixed Veryl/SystemVerilog hierarchies.
//!
//! SystemVerilog modules and packages are analyzed without building symbolic
//! `SimModule`/SLT graphs, then lowered directly to `celox_frontend_core::direct::Plan`
//! while delegating foreign (Veryl) instantiations back to the caller.

use super::*;
use celox_frontend_core::direct::{Action, Interpretation, Plan, Request};

/// Mutable elaboration state threaded through mutual Veryl/SV direct lowering.
pub struct DirectExternalState {
    design: sv::Design,
    warnings: Vec<crate::warning::PendingWarning>,
    active_sv: Vec<LoweredSvModuleKey>,
}

impl DirectExternalState {
    /// Drain collected SystemVerilog warnings into `warnings` with source
    /// locations resolved against `sources`.
    pub fn drain_warnings(
        &mut self,
        sources: &[(&str, &Path)],
        warnings: &mut Vec<crate::FrontendWarning>,
    ) {
        self.drain_warnings_with_preprocessed(sources, None, warnings);
    }

    /// Drain collected SystemVerilog warnings into `warnings`, resolving spans
    /// against `sources` and any observed files in `preprocessed`.
    pub fn drain_warnings_with_preprocessed(
        &mut self,
        sources: &[(&str, &Path)],
        preprocessed: Option<&crate::PreprocessedSv>,
        warnings: &mut Vec<crate::FrontendWarning>,
    ) {
        let pending = std::mem::take(&mut self.warnings);
        crate::warning::append_unique_warnings_with_preprocessed(
            sources,
            preprocessed,
            warnings,
            pending,
        );
    }
}

/// Direct-lowered SystemVerilog module and its declared port order.
pub struct DirectSvChild {
    pub plan: Plan,
    /// Declared port order: `(slot_index_in_plan_variables, restored_path_segments)`.
    pub port_order: Vec<(usize, Vec<String>)>,
}

/// Callback invoked when a SystemVerilog module instantiates a foreign (Veryl) module.
pub type ForeignDirectLowerer<'a> =
    dyn FnMut(&str, &mut DirectExternalState) -> Result<Option<Plan>, ParserError> + 'a;

/// Analyzed SystemVerilog specializations ready for direct mixed-language lowering.
pub struct DirectExternalHierarchy {
    analyzed: HashMap<String, AnalyzedSvModule>,
    module_ids: HashMap<LoweredSvModuleKey, ModuleId>,
    elaborated: HashMap<ModuleId, hierarchy::ElaboratedModule>,
    analyses: HashMap<ModuleId, sv::Ir>,
    foreign_targets: HashMap<LoweredSvModuleKey, String>,
    roots: HashMap<String, LoweredSvModuleKey>,
    resolved_nets: HashMap<LoweredSvModuleKey, (ModuleId, NetModule<ModuleId>)>,
    virtual_instances: Option<virtual_interfaces::Instances>,
    virtual_references: HashMap<ModuleId, Vec<hierarchy::HierarchicalReference>>,
    foreign_writes: HashMap<ModuleId, HashMap<String, hierarchy::ForeignWrites>>,
    site_homes: celox_design::SiteHomes,
    property_keys: Vec<u32>,
    property_names: Vec<String>,
    time_format: bool,
    dump_ports: bool,
    armed_event_ports: bool,
    has_packages: bool,
    four_state: bool,
    allow_inferred_latches: bool,
    temporaries: bool,
}

/// Prepare SystemVerilog specializations for direct mixed-language lowering
/// from already-preprocessed compilation units without re-preprocessing them.
/// Any generated `extra_sources` (such as interface behavior wrappers) are
/// parsed alongside them.
#[allow(clippy::too_many_arguments)]
pub fn prepare_direct_external_hierarchy_preprocessed(
    preprocessed: &crate::PreprocessedSv,
    extra_sources: &[(&str, &Path)],
    root_names: &HashSet<String>,
    foreign: &ExternalHierarchy,
    declarations: &[(&str, &Path)],
    four_state: bool,
    resolver: Option<&mut ForeignModuleResolver<'_>>,
    top_parameters: Option<(&str, &[(String, u64)])>,
    requests: &[SvModuleRequest],
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
) -> Result<(DirectExternalHierarchy, DirectExternalState), FrontendError> {
    let mut parsed = preprocessed.parse(analysis_options.first_duplicate_module)?;
    if !extra_sources.is_empty() {
        parsed.extend(sv::ParsedSource::parse_units(
            extra_sources,
            analysis_options.first_duplicate_module,
        )?);
    }
    let mut found = Vec::new();
    let result = prepare_direct_collecting(
        extra_sources,
        Some(parsed),
        root_names,
        foreign,
        declarations,
        four_state,
        resolver,
        top_parameters,
        requests,
        allow_inferred_latches,
        &mut found,
        analysis_options,
    );
    append_error_warnings(&result, &mut found);
    crate::warning::append_unique_warnings_with_preprocessed(
        extra_sources,
        Some(preprocessed),
        warnings,
        found,
    );
    result
}

/// Prepare SystemVerilog specializations for direct mixed-language lowering
/// without constructing symbolic `SimModule`s.
#[allow(clippy::too_many_arguments)]
pub fn prepare_direct_external_hierarchy(
    sources: &[(&str, &Path)],
    root_names: &HashSet<String>,
    foreign: &ExternalHierarchy,
    declarations: &[(&str, &Path)],
    four_state: bool,
    resolver: Option<&mut ForeignModuleResolver<'_>>,
    top_parameters: Option<(&str, &[(String, u64)])>,
    requests: &[SvModuleRequest],
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
) -> Result<(DirectExternalHierarchy, DirectExternalState), FrontendError> {
    let mut found = Vec::new();
    let result = prepare_direct_collecting(
        sources,
        None,
        root_names,
        foreign,
        declarations,
        four_state,
        resolver,
        top_parameters,
        requests,
        allow_inferred_latches,
        &mut found,
        analysis_options,
    );
    append_error_warnings(&result, &mut found);
    crate::warning::append_unique_warnings(sources, warnings, found);
    result
}

#[allow(clippy::too_many_arguments)]
fn prepare_direct_collecting(
    sources: &[(&str, &Path)],
    parsed: Option<Vec<sv::ParsedSource>>,
    root_names: &HashSet<String>,
    foreign: &ExternalHierarchy,
    declarations: &[(&str, &Path)],
    four_state: bool,
    mut resolver: Option<&mut ForeignModuleResolver<'_>>,
    top_parameters: Option<(&str, &[(String, u64)])>,
    requests: &[SvModuleRequest],
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    analysis_options: sv::AnalysisOptions,
) -> Result<(DirectExternalHierarchy, DirectExternalState), FrontendError> {
    let temporaries = analysis_options.shared_always_temporaries;
    let (analyzed, bound_names) = analyze_sources_with_requests(
        sources,
        Some(foreign),
        declarations,
        requests,
        Some(&root_names.iter().map(String::as_str).collect::<Vec<_>>()),
        parsed,
        analysis_options,
    )?;
    package_warnings(&analyzed, warnings);
    let mut design = analyzed
        .values()
        .next()
        .map_or_else(sv::Design::default, |module| module.packages.design());

    let mut names = root_names
        .iter()
        .filter(|&name| {
            analyzed.contains_key(name)
                || foreign.roots.contains_key(name)
                || requests.iter().any(|request| {
                    &request.alias == name
                        && analyzed.contains_key(bound_names.get(name).unwrap_or(&request.module))
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    names.sort();

    let mut module_ids = HashMap::default();
    let mut specialization_parents = HashMap::default();
    let mut queue = Vec::new();
    let mut requested_roots = HashMap::default();
    for name in names {
        let mut key = LoweredSvModuleKey::base(name.clone());
        if let Some(request) = requests.iter().find(|request| request.alias == name) {
            key.name = bound_names
                .get(&request.alias)
                .unwrap_or(&request.module)
                .clone();
            key.parameter_overrides = request
                .parameters
                .iter()
                .map(|(name, value)| LoweredSvParameterOverride {
                    name: name.clone(),
                    value: Some(value.expression()),
                    bound_type: None,
                    bound_pattern: None,
                })
                .collect();
            requested_roots.insert(name.clone(), key.clone());
        }
        if let Some((top, parameters)) = top_parameters
            && name == top
            && analyzed.contains_key(top)
        {
            key.parameter_overrides = parameters
                .iter()
                .map(|(name, value)| LoweredSvParameterOverride {
                    name: name.clone(),
                    value: Some(sv::ir::ConstExpr::Literal(value.to_string())),
                    bound_type: None,
                    bound_pattern: None,
                })
                .collect();
        }
        if module_ids.contains_key(&key) {
            continue;
        }
        let module_id = ModuleId(module_ids.len());
        module_ids.insert(key.clone(), module_id);
        queue.push(key);
    }

    let mut elaborated = HashMap::default();
    let mut analyses = HashMap::default();
    let mut foreign_signatures: HashMap<ModuleId, ExternalModule> = HashMap::default();
    let mut foreign_targets = HashMap::default();
    let mut properties = BTreeSet::new();
    let mut time_format = false;
    let mut dump_ports = false;
    let mut armed_event_ports = false;
    let mut has_nets = false;

    let mut index = 0;
    while index < queue.len() {
        let key = queue[index].clone();
        index += 1;
        let module_id = module_ids[&key];
        if foreign.roots.contains_key(&key.name) {
            if !key.defparams.is_empty() {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "defparam below foreign module `{}`",
                    key.name
                ))
                .into());
            }
            let specialized;
            let signature = if key.parameter_overrides.is_empty() {
                &foreign.modules[&foreign.roots[&key.name]]
            } else {
                let Some(resolver) = resolver.as_deref_mut() else {
                    return Err(sv::AnalyzerError::Unsupported(format!(
                        "foreign module parameter specialization `{}`",
                        key.name
                    ))
                    .into());
                };
                let parameters = key
                    .parameter_overrides
                    .iter()
                    .map(|parameter| {
                        let value = parameter
                            .value
                            .as_ref()
                            .and_then(SvParameterValue::from_expression)
                            .ok_or_else(|| {
                                sv::AnalyzerError::Unsupported(format!(
                                    "foreign parameter `{}` without a numeric value",
                                    parameter.name
                                ))
                            })?;
                        Ok((parameter.name.clone(), value))
                    })
                    .collect::<Result<Vec<_>, sv::AnalyzerError>>()?;
                specialized = resolver(&key.name, &parameters)?;
                &specialized
            };
            if let Some(var) = signature
                .sim_module
                .variables
                .values()
                .find(|var| var.kind == VariableKind::Ref)
            {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "ref port `{}` of `{}` in a mixed-language hierarchy",
                    var.path.join("."),
                    signature.sim_module.name
                ))
                .into());
            }
            foreign_targets.insert(key.clone(), signature.sim_module.name.clone());
            foreign_signatures.insert(module_id, signature.clone());
            for name in &signature.unresolved_instances {
                let mut dependency = LoweredSvModuleKey::base(name.clone());
                if let Some(request) = requests.iter().find(|request| &request.alias == name) {
                    dependency.name = bound_names.get(name).unwrap_or(&request.module).clone();
                    dependency.parameter_overrides = request
                        .parameters
                        .iter()
                        .map(|(name, value)| LoweredSvParameterOverride {
                            name: name.clone(),
                            value: Some(value.expression()),
                            bound_type: None,
                            bound_pattern: None,
                        })
                        .collect();
                    requested_roots.insert(name.clone(), dependency.clone());
                }
                if !analyzed.contains_key(&dependency.name)
                    && !foreign.roots.contains_key(&dependency.name)
                {
                    continue;
                }
                if !module_ids.contains_key(&dependency) {
                    let id = ModuleId(module_ids.len());
                    module_ids.insert(dependency.clone(), id);
                    queue.push(dependency);
                }
            }
            continue;
        }
        let base = analyzed
            .get(&key.name)
            .ok_or_else(|| unsupported_sv_instance(key.name.clone()))?;
        let ir = analyze_specialization(
            base,
            &mut design,
            &key,
            sv::ast::ResolvedHierarchy::default(),
            sv::ast::HierarchicalAccess::default(),
            warnings,
        )?;
        let source = ir
            .modules()
            .iter()
            .find(|module| module.name() == base.name)
            .ok_or_else(|| sv::AnalyzerError::Unsupported(format!("module `{}`", base.name)))?;
        warnings.extend(crate::warning::elaboration_warnings(
            source.elaboration_messages(),
            source.name(),
        ));
        let decl = hierarchy::ElaboratedModule::from_declarations(source, &key)?;
        ff::watched_properties(source, &mut properties);
        let tasks = ff::shared_tasks(source);
        time_format |= tasks.time_format | ff::calls_time_format(source);
        dump_ports |= tasks.dump_ports;
        armed_event_ports |= !procedural::ModuleTables::event_roots(source).is_empty();
        has_nets |= source.ports().iter().any(|p| p.is_interconnect())
            || source.signals().iter().any(|s| s.is_interconnect());
        for instance in decl.instances() {
            let child_key = LoweredSvModuleKey::instance_key(instance);
            if !analyzed.contains_key(&child_key.name)
                && !foreign.roots.contains_key(&child_key.name)
            {
                continue;
            }
            if !module_ids.contains_key(&child_key) {
                register_specialization_parent(&child_key, &key, &mut specialization_parents)?;
                let child_id = ModuleId(module_ids.len());
                module_ids.insert(child_key.clone(), child_id);
                queue.push(child_key);
            }
        }
        elaborated.insert(module_id, decl);
        analyses.insert(module_id, ir);
    }

    let mut has_packages = false;
    if let Some(module) = analyzed.values().next() {
        has_packages = module
            .packages
            .specialized_state_modules_unordered(&design)
            .next()
            .is_some();
        package_watched_properties(&module.packages, &design, &mut properties);
        time_format |= packages_call_time_format(&module.packages, &design);
        armed_event_ports |= module
            .packages
            .specialized_state_modules_unordered(&design)
            .any(|module| !procedural::ModuleTables::event_roots(module).is_empty());
    }

    let overrides = exported_overrides(analyses.values())?;
    if let Some(export) = overrides.iter().find(|export| export.wrapper.is_some()) {
        return Err(sv::AnalyzerError::Unsupported(format!(
            "override `{}` of a module class that selects among module instances, in a mixed-language hierarchy",
            export.template.name
        ))
        .into());
    }
    for ir in analyses.values() {
        for module in ir.modules() {
            if let Some(port) = module
                .ports()
                .iter()
                .find(|port| port.direction() == sv::ir::PortDirection::Ref)
            {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "ref port `{}` of `{}` in a mixed-language hierarchy",
                    port.name(),
                    module.name()
                ))
                .into());
            }
        }
    }

    let mut roots: HashMap<_, _> = module_ids
        .keys()
        .filter(|key| {
            key.enclosing.is_none()
                && key.parameter_overrides.is_empty()
                && key.defparams.is_empty()
        })
        .map(|key| (key.name.clone(), key.clone()))
        .collect();
    roots.extend(requested_roots);
    if let Some((top, _)) = top_parameters
        && let Some(key) = queue.iter().find(|key| key.name == top)
    {
        roots.insert(top.to_string(), key.clone());
    }

    let sv_root_id = top_parameters
        .and_then(|(top, _)| roots.get(top))
        .or_else(|| {
            (root_names.len() == 1)
                .then(|| root_names.iter().next().and_then(|name| roots.get(name)))
                .flatten()
        })
        .and_then(|key| module_ids.get(key).copied())
        .filter(|id| !foreign_signatures.contains_key(id));

    let virtual_interfaces_def = design.virtual_interfaces().cloned();
    let definitions = virtual_interfaces::Definitions {
        interfaces: virtual_interfaces_def.as_deref(),
        modules: HashMap::default(),
        outward: HashMap::default(),
    };
    let virtual_instances =
        sv_root_id
            .filter(|_| definitions.interfaces.is_some())
            .map(|root_id| {
                virtual_interfaces::Instances::elaborate(
                    root_id,
                    &module_ids,
                    &elaborated,
                    &definitions,
                )
            });
    let port_homes = sv_root_id
        .map(|root_id| virtual_interfaces::port_homes(root_id, &module_ids, &elaborated))
        .unwrap_or_default();
    let virtual_ids = virtual_instances
        .as_ref()
        .map(|instances| instances.ids())
        .unwrap_or_default();
    let site_homes = celox_design::SiteHomes {
        instances: virtual_instances
            .as_ref()
            .map(|instances| instances.site_homes())
            .unwrap_or_default(),
        ports: port_homes,
    };

    let expansion = sv::ir::InstanceExpansion::new(&virtual_ids, &overrides);
    for ir in analyses.values_mut() {
        ir.expand_instances(&expansion);
    }

    let mut virtual_references: HashMap<ModuleId, Vec<hierarchy::HierarchicalReference>> =
        HashMap::default();
    let mut foreign_writes: HashMap<ModuleId, HashMap<String, hierarchy::ForeignWrites>> =
        HashMap::default();
    if let Some(instances) = &virtual_instances {
        let keys: HashMap<ModuleId, &LoweredSvModuleKey> =
            module_ids.iter().map(|(key, &id)| (id, key)).collect();
        for (&module_id, ir) in &analyses {
            let Some(key) = keys.get(&module_id) else {
                continue;
            };
            let Some(module) = ir.modules().iter().find(|m| m.name() == key.name) else {
                continue;
            };
            let references = instances.references(module, &definitions, &mut design);
            if references.is_empty() {
                continue;
            }
            hierarchy::collect_virtual_writes(module, &references, &mut foreign_writes);
            virtual_references.insert(module_id, references);
        }
    }

    let property_names = property_change_names(&properties);
    let property_keys: Vec<_> = properties.into_iter().collect();

    let resolved_nets = if has_nets {
        resolve_mixed_nets(&module_ids, &elaborated, &analyses, &foreign_signatures)
            .unwrap_or_default()
    } else {
        HashMap::default()
    };

    let hierarchy = DirectExternalHierarchy {
        analyzed,
        module_ids,
        elaborated,
        analyses,
        foreign_targets,
        roots,
        resolved_nets,
        virtual_instances,
        virtual_references,
        foreign_writes,
        site_homes,
        property_keys,
        property_names,
        time_format,
        dump_ports,
        armed_event_ports,
        has_packages,
        four_state,
        allow_inferred_latches,
        temporaries,
    };
    let state = DirectExternalState {
        design,
        warnings: Vec::new(),
        active_sv: Vec::new(),
    };
    Ok((hierarchy, state))
}

fn resolve_mixed_nets(
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    elaborated: &HashMap<ModuleId, hierarchy::ElaboratedModule>,
    analyses: &HashMap<ModuleId, sv::Ir>,
    foreign_signatures: &HashMap<ModuleId, ExternalModule>,
) -> Option<HashMap<LoweredSvModuleKey, (ModuleId, NetModule<ModuleId>)>> {
    let dummy = sv::ParsedSource::parse(
        "module __celox_foreign(); endmodule",
        Path::new("<foreign-signature>"),
    )
    .ok()?;
    let dummy_ir = dummy
        .analyze_module(
            "__celox_foreign",
            &HashMap::default(),
            &[],
            &[],
            &sv::ModuleInterfaces::default(),
            &sv::Packages::default(),
            &mut sv::Design::default(),
        )
        .ok()?;
    let mut ids = module_ids.clone();
    let mut modules = HashMap::default();
    for (key, &id) in module_ids {
        if let Some(ir) = analyses.get(&id) {
            let module = ir.modules().iter().find(|m| m.name() == key.name)?;
            let constants = module_constants_with_overrides(module, &[]);
            let parameter_types = module_parameter_types(module);
            let decl = declare_variables(
                module,
                &constants,
                &parameter_types,
                &HashMap::default(),
                DeclarationMode::Direct,
                &mut Vec::new(),
            )
            .ok()?;
            let instances = elaborated
                .get(&id)
                .map(|decl| decl.instances().to_vec())
                .unwrap_or_default();
            modules.insert(
                id,
                NetModule {
                    source: std::sync::Arc::new(module.clone()),
                    variables: decl.variables,
                    signal_names: decl.name_to_id,
                    constants,
                    parameter_types,
                    instances,
                    interconnect_names: interconnect_names(module),
                    interconnect_resolutions: HashMap::default(),
                    interconnect_element_resolutions: HashMap::default(),
                    inout_driven_inside: HashSet::default(),
                    body: id,
                },
            );
        } else {
            let signature = foreign_signatures.get(&id)?;
            let variables: HashMap<_, _> = signature
                .sim_module
                .variables
                .iter()
                .map(|(&var_id, variable)| {
                    (
                        var_id,
                        SvVariable {
                            float: None,
                            value_kind: celox_design::ValueKind::Bits,
                            path: vec![variable.path.join("$")],
                            width: variable.metadata.width,
                            signed: variable.signed,
                            is_4state: variable.metadata.is_4state,
                            is_unpacked_struct: false,
                            embedded_strings: None,
                            union_default: None,
                            packed_ranges: variable
                                .packed_dims
                                .iter()
                                .map(|&width| ((width - 1) as i128, 0))
                                .collect(),
                            array_dims: variable.metadata.array_dims.clone(),
                            unpacked_ranges: variable.unpacked_ranges.clone(),
                            domain_kind: variable.metadata.kind,
                            kind: variable.kind,
                            type_kind: variable.metadata.type_kind,
                            source: variable.source.clone(),
                            hidden: !variable.module_affiliated,
                            force_control: None,
                            sampled_from: None,
                            history_of: None,
                            activation_scratch: false,
                        },
                    )
                })
                .collect();
            let signal_names = variables
                .iter()
                .map(|(&var_id, variable)| (variable.path.join("."), var_id))
                .collect();
            modules.insert(
                id,
                NetModule {
                    source: std::sync::Arc::new(dummy_ir.modules()[0].clone()),
                    variables,
                    signal_names,
                    constants: HashMap::default(),
                    parameter_types: HashMap::default(),
                    instances: Vec::new(),
                    interconnect_names: HashSet::default(),
                    interconnect_resolutions: HashMap::default(),
                    interconnect_element_resolutions: HashMap::default(),
                    inout_driven_inside: HashSet::default(),
                    body: id,
                },
            );
        }
    }
    resolve_types(&mut ids, &mut modules, HashMap::default()).ok()?;
    ids.into_iter()
        .map(|(key, id)| Some((key, (id, modules.remove(&id)?))))
        .collect()
}

impl DirectExternalHierarchy {
    /// Whether `name` is an analyzed SystemVerilog root (or specialized alias).
    pub fn contains_sv_root(&self, name: &str) -> bool {
        self.roots
            .get(name)
            .is_some_and(|key| !self.foreign_targets.contains_key(key))
    }

    /// Global time precision declared across the SystemVerilog sources.
    pub fn precision(&self) -> Result<celox_design::TimePrecision, FrontendError> {
        let Some(base) = self.analyzed.values().next() else {
            return Ok(celox_design::TimePrecision::default());
        };
        celox_design::TimePrecision::try_from(base.packages.global_time_precision())
            .map_err(|e| sv::AnalyzerError::Unsupported(e.to_string()).into())
    }

    fn source(&self, key: &LoweredSvModuleKey) -> Option<&sv::ir::Module> {
        let id = if key.interconnect_descriptor.is_empty() {
            self.module_ids.get(key)?
        } else {
            self.module_ids.get(&cloned_from(key))?
        };
        self.analyses
            .get(id)?
            .modules()
            .iter()
            .find(|m| m.name() == key.name)
    }

    fn inout_nets<'a>(
        &self,
        module: &'a sv::ir::Module,
        children: &'a [LoweredSvInstance],
    ) -> Option<HashSet<&'a str>> {
        use sv::ir::PortDirection::Inout;

        let mut names: HashSet<_> = module
            .ports()
            .iter()
            .filter(|p| p.direction() == Inout)
            .map(|p| p.name())
            .collect();
        for instance in children {
            let child_key = LoweredSvModuleKey::instance_key(instance);
            let Some(source) = self.source(&child_key) else {
                // Foreign (Veryl) children have no SV inout ports.
                continue;
            };
            let coerced = source.coerce_driven_input_nets();
            let child = coerced.as_ref().unwrap_or(source);
            let ports: HashSet<_> = child
                .ports()
                .iter()
                .filter(|p| p.direction() == Inout)
                .map(|p| p.name())
                .collect();
            for connection in &instance.port_connections {
                if ports.contains(connection.formal.as_str())
                    && let Some(sv::ir::Expr::Ident(name)) = &connection.actual_expr
                {
                    names.insert(name.as_str());
                }
            }
        }
        Some(names)
    }

    /// Lower the named SV root (or request alias) into an unscheduled direct `Plan`.
    pub fn lower_root(
        &self,
        name: &str,
        mode: Interpretation,
        is_top: bool,
        state: &mut DirectExternalState,
        foreign: &mut ForeignDirectLowerer<'_>,
    ) -> Result<Option<DirectSvChild>, FrontendError> {
        let Some(key) = self.roots.get(name) else {
            return Err(ParserError::MissingExternalModule {
                name: name.to_owned(),
                source_location: None,
            }
            .into());
        };
        self.lower_instance(key, mode, is_top, state, foreign)
    }

    fn lower_instance(
        &self,
        key: &LoweredSvModuleKey,
        mode: Interpretation,
        is_top: bool,
        state: &mut DirectExternalState,
        foreign: &mut ForeignDirectLowerer<'_>,
    ) -> Result<Option<DirectSvChild>, FrontendError> {
        if state.active_sv.contains(key) {
            return Err(ParserError::illegal_context(
                "recursive mixed-language module instantiation",
                key.name.clone(),
                None,
            )
            .into());
        }
        if let Some(veryl_name) = self.foreign_targets.get(key) {
            return match foreign(veryl_name, state)? {
                Some(plan) => Ok(Some(DirectSvChild {
                    plan,
                    port_order: Vec::new(),
                })),
                None => Ok(None),
            };
        }
        let resolved = self.resolved_nets.get(key).map(|(_, graph)| graph);
        let id = match resolved {
            Some(graph) => graph.body,
            None => match self.module_ids.get(key) {
                Some(&id) => id,
                None => {
                    return Err(ParserError::MissingExternalModule {
                        name: key.name.clone(),
                        source_location: None,
                    }
                    .into());
                }
            },
        };
        let Some(module) = self.source(key) else {
            return Ok(None);
        };
        let coerced = (!is_top)
            .then(|| module.coerce_driven_input_nets())
            .flatten();
        let module = coerced.as_ref().unwrap_or(module);
        if is_top
            && let Some(port) = module
                .ports()
                .iter()
                .find(|p| p.direction() == sv::ir::PortDirection::Inout)
        {
            return Err(unsupported_sv_inout(port.name().to_owned()).into());
        }
        if self.virtual_instances.is_none()
            && module
                .interface_handles()
                .iter()
                .any(|handle| handle.handle != sv::ir::MODULE_HANDLE)
        {
            return Ok(None);
        }
        let children = match resolved {
            Some(graph) => graph.instances.as_slice(),
            None => self
                .elaborated
                .get(&id)
                .map(|decl| decl.instances())
                .unwrap_or(&[]),
        };
        let shared;
        let module = if self.property_keys.is_empty() {
            module
        } else {
            shared = module.clone().with_shared_variables(
                ff::PROPERTY_CHANGES,
                &self.property_names,
                ff::PROPERTY_CHANGES_WIDTH,
            );
            &shared
        };
        let formatted;
        let module = if self.time_format {
            formatted = module.clone().with_shared_variables(
                ff::TIME_FORMAT,
                &[ff::TIME_FORMAT.to_owned()],
                celox_design::time_format::WIDTH,
            );
            &formatted
        } else {
            module
        };
        let Some(base) = self.analyzed.get(&key.name) else {
            return Ok(None);
        };
        state.active_sv.push(key.clone());
        let mut diagnostic = direct::Diagnostics::default();
        let mut child_error: Option<FrontendError> = None;
        let mut resized_nets = std::collections::BTreeMap::new();
        let no_foreign_writes = HashMap::default();
        let plan = direct::lower_with(
            module,
            self.four_state,
            mode,
            self.allow_inferred_latches,
            SharedAlways {
                temporaries: self.temporaries,
                event_inputs: if self.armed_event_ports {
                    event_inputs::Shared::Ports
                } else {
                    event_inputs::Shared::Local
                },
                ..Default::default()
            },
            self.foreign_writes.get(&id).unwrap_or(&no_foreign_writes),
            &[],
            &self.property_keys,
            self.dump_ports,
            resolved,
            || self.inout_nets(module, children),
            &base.interface_member_paths,
            &mut diagnostic,
            None,
            |ctx, plan, _| {
                let mut indices = HashMap::default();
                let has_aggregate = !children.is_empty()
                    && (module
                        .ports()
                        .iter()
                        .any(|p| needs_aggregate_check(p.r#type()))
                        || module
                            .signals()
                            .iter()
                            .any(|s| needs_aggregate_check(s.r#type())));
                for instance in children {
                    let offset = indices.entry(&instance.instance_name).or_insert(0usize);
                    if *offset >= instance.array_element.map_or(1, |(_, count)| count) {
                        return None;
                    }
                    let index = instance.element_index().unwrap_or(0);
                    *offset += 1;
                    let child_key = LoweredSvModuleKey::instance_key(instance);
                    if !self.module_ids.contains_key(&child_key)
                        && !self.foreign_targets.contains_key(&child_key)
                    {
                        child_error = Some(
                            ParserError::MissingExternalModule {
                                name: child_key.name,
                                source_location: None,
                            }
                            .into(),
                        );
                        return None;
                    }
                    let source = self.source(&child_key);
                    let connections = if let Some(source) = source {
                        let mut connections = expand_structure_connections(
                            &instance.port_connections,
                            module,
                            source,
                            Some(&mut state.design),
                        )
                        .ok()?;
                        if connections.iter().any(|conn| conn.bound_pattern.is_some()) {
                            bind_port_patterns(connections.to_mut(), source, &mut state.design)
                                .ok()?;
                        }
                        if has_aggregate
                            || source
                                .ports()
                                .iter()
                                .any(|p| needs_aggregate_check(p.r#type()))
                            || connections.iter().any(|c| c.union_actual.is_some())
                        {
                            check_aggregate_port_connections(
                                module,
                                source,
                                &connections,
                                &state.design,
                            )
                            .ok()?;
                        }
                        connections
                    } else {
                        std::borrow::Cow::Borrowed(instance.port_connections.as_slice())
                    };
                    let child = match self.lower_instance(&child_key, mode, false, state, foreign) {
                        Ok(Some(child)) => child,
                        Ok(None) => return None,
                        Err(error) => {
                            child_error = Some(error);
                            return None;
                        }
                    };
                    direct_hierarchy::connect(
                        ctx,
                        plan,
                        child.plan,
                        source,
                        &connections,
                        instance,
                        index,
                        &mut resized_nets,
                    )?;
                }
                Some(())
            },
        );
        state.active_sv.pop();
        if let Some(error) = child_error {
            return Err(error);
        }
        if let Some(error) = diagnostic.error {
            return Err(error.into());
        }
        let Some(mut plan) = plan else {
            return Ok(None);
        };
        state.warnings.extend(diagnostic.warnings);
        if !resized_nets.is_empty()
            && direct_hierarchy::join_inouts(&mut plan, resized_nets, self.four_state).is_none()
        {
            return Ok(None);
        }
        plan.scale = super::super::specialize::scope_time_scale(&base.packages, &base.name)?;
        let first_child = plan
            .instances
            .first()
            .map_or(plan.variables.len(), |inst| inst.first);
        for var in &mut plan.variables[..first_child] {
            var.path = var
                .path
                .iter()
                .flat_map(|segment| {
                    restore_interface_path(segment, &base.interface_member_paths)
                        .unwrap_or_else(|| vec![segment.clone()])
                })
                .collect();
        }
        let port_order = plan.variables[..first_child]
            .iter()
            .enumerate()
            .filter(|(_, var)| var.var_kind.is_port())
            .map(|(slot, var)| (slot, var.path.clone()))
            .collect();
        Ok(Some(DirectSvChild { plan, port_order }))
    }

    /// Finalize a combined mixed-language root `Plan`: resolve bindings, link
    /// shared SV packages, check untimed SV processes, bind forces and events,
    /// set global precision, and schedule combinational logic.
    pub fn finalize_root(
        &self,
        mut plan: Plan,
        mode: Interpretation,
        sv_top_name: Option<&str>,
        state: &mut DirectExternalState,
    ) -> Result<Option<Plan>, FrontendError> {
        if !plan.bindings.is_empty()
            || self.virtual_instances.is_some()
            || !self.virtual_references.is_empty()
        {
            use celox_frontend_core::symbolic::artifact::HierarchicalStart;
            let mut slots: Vec<usize> = (0..plan.variables.len()).collect();
            let mut referenced_nets = HashMap::default();
            if let Some(root_id) = sv_top_name
                .and_then(|top| self.roots.get(top))
                .and_then(|key| self.module_ids.get(key).copied())
            {
                let mut scopes = HashMap::default();
                let mut scopes_in_order = vec![(&[][..], 0usize, root_id)];
                scopes.insert(&[][..], (0usize, root_id));
                for (i, instance) in plan.instances.iter().enumerate() {
                    let Some((name, parent)) = instance.path.split_last() else {
                        continue;
                    };
                    let Some(&(_, parent_module)) = scopes.get(parent) else {
                        continue;
                    };
                    let Some(decl) = self.elaborated.get(&parent_module) else {
                        continue;
                    };
                    let Some(child) = decl.instance_at(name) else {
                        continue;
                    };
                    let Some(&child_id) = self
                        .module_ids
                        .get(&LoweredSvModuleKey::instance_key(child))
                    else {
                        continue;
                    };
                    scopes.insert(instance.path.as_slice(), (i + 1, child_id));
                    scopes_in_order.push((instance.path.as_slice(), i + 1, child_id));
                }
                let find = |scope: usize, name: &str| {
                    let start = if scope == 0 {
                        0
                    } else {
                        plan.instances[scope - 1].first
                    };
                    let end = plan
                        .instances
                        .get(scope)
                        .map_or(plan.variables.len(), |i| i.first);
                    (start..end).find(|&i| {
                        let path = &plan.variables[i].path;
                        path.first().is_some_and(|s| s == name)
                            || (path.len() > 1 && path.join("$") == name)
                    })
                };
                for (path, scope, module) in scopes_in_order {
                    if let Some(instances) = &self.virtual_instances {
                        let start = if scope == 0 {
                            0
                        } else {
                            plan.instances[scope - 1].first
                        };
                        let end = plan
                            .instances
                            .get(scope)
                            .map_or(plan.variables.len(), |i| i.first);
                        for address in start..end {
                            let var = &plan.variables[address];
                            let [name] = var.path.as_slice() else {
                                continue;
                            };
                            if let Some(sv::VirtualInterfaceSignal::Identity { handle }) =
                                sv::VirtualInterfaceSignal::of(name)
                            {
                                let Some(value) = instances.identity(path, handle) else {
                                    return Ok(None);
                                };
                                plan.initial.push(InitialStateValue {
                                    address,
                                    data: celox_design::InitialStateData::Packed {
                                        value: value.into(),
                                        mask: BigUint::default(),
                                        written_mask: (BigUint::from(1u8) << var.width) - 1u8,
                                    },
                                });
                            }
                        }
                    }
                    for reference in self.virtual_references.get(&module).into_iter().flatten() {
                        if reference.signal.local || reference.signal.constant.is_some() {
                            continue;
                        }
                        let mut target = match reference.start {
                            HierarchicalStart::Root => Vec::new(),
                            HierarchicalStart::Ancestor(levels) => {
                                let Some(prefix_len) = path.len().checked_sub(levels) else {
                                    return Ok(None);
                                };
                                path[..prefix_len].to_vec()
                            }
                        };
                        target.extend(reference.path.iter().cloned());
                        let Some(&(owner, id)) = scopes.get(target.as_slice()) else {
                            return Ok(None);
                        };
                        let Some((_, name)) = reference.targets.iter().find(|(key, _)| *key == id)
                        else {
                            return Ok(None);
                        };
                        let Some(alias) = find(scope, &reference.signal.name) else {
                            return Ok(None);
                        };
                        let Some(slot) = find(owner, name) else {
                            return Ok(None);
                        };
                        if plan.variables[alias].width != plan.variables[slot].width {
                            return Ok(None);
                        }
                        if reference.signal.is_net
                            && let Some((key, _)) =
                                self.module_ids.iter().find(|(_, target)| **target == id)
                            && let Some(target_mod) = self.source(key)
                            && let Some(kind) = target_mod
                                .signals()
                                .iter()
                                .find(|s| s.name() == name)
                                .map(|s| s.net_resolution())
                                .or_else(|| {
                                    target_mod
                                        .ports()
                                        .iter()
                                        .find(|p| p.name() == name)
                                        .map(|p| p.net_resolution())
                                })
                        {
                            referenced_nets.insert(slot, kind);
                        }
                        if let Some(local) = plan.forces.iter().find(|f| f.target == alias) {
                            let Some(target_force) = plan.forces.iter().find(|f| f.target == slot)
                            else {
                                return Ok(None);
                            };
                            slots[local.enable] = target_force.enable;
                            slots[local.value] = target_force.value;
                            if let (Some(left), Some(right)) = (local.hold, target_force.hold) {
                                slots[left] = right;
                            }
                        }
                        slots[alias] = slot;
                    }
                }
            }
            for (formal, actual) in std::mem::take(&mut plan.bindings) {
                slots[formal] = actual;
            }
            for i in 0..slots.len() {
                let mut owner = slots[i];
                let mut remaining = slots.len();
                while slots[owner] != owner {
                    owner = slots[owner];
                    let Some(next) = remaining.checked_sub(1) else {
                        return Ok(None);
                    };
                    remaining = next;
                }
                slots[i] = owner;
            }
            for (alias, &target) in slots.iter().enumerate() {
                if alias == target {
                    continue;
                }
                if plan.variables[alias].var_kind == VariableKind::Inout {
                    referenced_nets.insert(target, sv::ast::NetResolution::Wire);
                }
                let source = plan.variables[alias].metadata.clone();
                if source.kind != DomainKind::Other {
                    let actual = &mut plan.variables[target].metadata;
                    if actual.kind != DomainKind::Other && actual.kind != source.kind {
                        return Ok(None);
                    }
                    actual.kind = source.kind;
                    actual.type_kind = source.type_kind;
                    plan.variables[alias].metadata.kind = DomainKind::Other;
                }
            }
            plan.bind_references(&slots);
            if direct::join_references(&mut plan, &referenced_nets, self.four_state).is_none() {
                return Ok(None);
            }
        }

        if (self.has_packages || !self.property_keys.is_empty() || self.time_format)
            && let Some(any_module) = self.analyzed.values().next()
        {
            let packages = &any_module.packages;
            let mut diagnostic = direct::Diagnostics::default();
            let mut storage = HashMap::default();
            let modules = shared_package_states(
                packages.specialized_state_modules(&state.design),
                &self.property_names,
                self.time_format,
            );
            for module in modules {
                let Some(mut pkg_state) = direct::lower_with(
                    &module,
                    self.four_state,
                    mode,
                    self.allow_inferred_latches,
                    SharedAlways {
                        event_inputs: if self.armed_event_ports {
                            event_inputs::Shared::Ports
                        } else {
                            event_inputs::Shared::Local
                        },
                        ..Default::default()
                    },
                    &HashMap::default(),
                    &[],
                    &self.property_keys,
                    false,
                    None,
                    || Some(HashSet::default()),
                    &HashMap::default(),
                    &mut diagnostic,
                    None,
                    |_, _, _| Some(()),
                ) else {
                    if let Some(error) = diagnostic.error {
                        return Err(error.into());
                    }
                    return Ok(None);
                };
                let name = module.name();
                pkg_state.scale = super::super::specialize::scope_time_scale(packages, name)?;
                let base = plan.variables.len();
                let mut names = HashMap::default();
                for (slot, variable) in pkg_state.variables.iter().enumerate() {
                    if let [var_name] = variable.path.as_slice() {
                        names.insert(var_name.clone(), base + slot);
                    }
                }
                if storage.insert(name.to_owned(), names).is_some() {
                    return Ok(None);
                }
                plan.append(&format!("{name}::"), pkg_state);
            }
            if let Some(error) = diagnostic.error {
                return Err(error.into());
            }
            state.warnings.extend(diagnostic.warnings);
            let mut slots: Vec<_> = (0..plan.variables.len()).collect();
            for (alias, package, name) in plan.imports.drain(..) {
                let Some(&slot) = storage.get(&package).and_then(|table| table.get(&name)) else {
                    return Ok(None);
                };
                if plan.variables[alias].metadata != plan.variables[slot].metadata
                    || plan.variables[alias].kind != DomainKind::Other
                {
                    return Ok(None);
                }
                slots[alias] = slot;
            }
            plan.bind_references(&slots);
        }

        if mode == Interpretation::Rtl && !plan.processes.is_empty() {
            let (callable, sv_procs): (Vec<_>, Vec<_>) = plan
                .processes
                .drain(..)
                .partition(|p| p.kind == celox_design::ProcessKind::Callable);
            if !sv_procs.is_empty() {
                let fallback_origin = sv_procs
                    .iter()
                    .find(|p| p.kind != celox_design::ProcessKind::Initializer)
                    .unwrap_or(&sv_procs[0])
                    .origin
                    .clone();
                plan.processes = sv_procs;
                if direct_hierarchy::constant_initializers(&mut plan).is_none() {
                    return Err(ParserError::ProcessRequiresSimulation(fallback_origin).into());
                }
            }
            plan.processes = callable;
        }

        if !plan.forces.is_empty() {
            if let Some(top) = sv_top_name
                && let Some(key) = self.roots.get(top)
                && let Some(source) = self.source(key)
            {
                validate_forced_inputs(source)?;
            }
            if direct::bind_forces(&mut plan, self.four_state).is_none() {
                return Ok(None);
            }
        }

        // A Veryl testbench reset generator starts with the project fallback
        // polarity; let concrete downstream reset ports override it through
        // intermediate wires and SV wrappers during event binding.
        let mut tb_reset_fallbacks = Vec::new();
        if mode == Interpretation::Rtl {
            for action in plan.processes.iter().flat_map(|p| &p.actions) {
                if let Action::Testbench(Request::Reset { signal, .. }) = action
                    && !plan.reset_clock_map.contains_key(signal)
                    && !plan.ff.iter().any(|(event, _)| event == signal)
                    && !tb_reset_fallbacks.iter().any(|(slot, _, _)| slot == signal)
                {
                    tb_reset_fallbacks.push((
                        *signal,
                        plan.variables[*signal].kind,
                        plan.variables[*signal].type_kind,
                    ));
                    plan.variables[*signal].metadata.kind = DomainKind::Other;
                    plan.variables[*signal].metadata.type_kind = PortTypeKind::Bit;
                }
            }
        }
        if bind_direct_events(&mut plan, mode).is_none() {
            return Ok(None);
        }
        if mode == Interpretation::Rtl {
            for (signal, kind, type_kind) in tb_reset_fallbacks {
                if plan.variables[signal].type_kind == PortTypeKind::Bit {
                    plan.variables[signal].metadata.kind = kind;
                    plan.variables[signal].metadata.type_kind = type_kind;
                }
            }
            for action in plan.processes.iter_mut().flat_map(|p| &mut p.actions) {
                if let Action::Testbench(Request::Reset { signal, low, .. }) = action {
                    *low = matches!(
                        plan.variables[*signal].type_kind,
                        PortTypeKind::ResetAsyncLow | PortTypeKind::ResetSyncLow
                    );
                }
            }
        }
        if plan.bind_host_scopes(&self.site_homes).is_none() {
            return Ok(None);
        }
        if !self.analyzed.is_empty() {
            plan.precision = self.precision()?;
        }
        let plan = plan
            .try_schedule_observed()
            .map_err(|reason| ParserError::illegal_context("signal dependencies", reason, None))?;
        Ok(Some(plan))
    }
}
