//! Parameter specializations of a module and their lowering.

use super::*;

/// Bound parameter-changing recursion along one instantiation path. Independent
/// siblings may have any number of distinct parameter specializations. Repeated
/// identical keys are handled by the hierarchy cycle checks.
pub(super) fn register_specialization_parent(
    child: &LoweredSvModuleKey,
    parent: &LoweredSvModuleKey,
    parents: &mut HashMap<LoweredSvModuleKey, LoweredSvModuleKey>,
) -> Result<(), ParserError> {
    let mut ancestor = Some(parent);
    let mut occurrences = 1usize;
    while let Some(key) = ancestor {
        if key.name == child.name {
            occurrences += 1;
            if occurrences > MAX_SV_RECURSIVE_SPECIALIZATIONS {
                return Err(sv_specialization_limit_error(child.name.clone()));
            }
        }
        ancestor = parents.get(key);
    }
    parents.insert(child.clone(), parent.clone());
    Ok(())
}

fn sv_specialization_limit_error(name: String) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "systemverilog module specialization limit exceeded (possible recursive instantiation)",
        name,
        None,
    )
}

pub(super) fn validate_sv_module_graph(
    key: &LoweredSvModuleKey,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
    active: &mut HashSet<LoweredSvModuleKey>,
    complete: &mut HashSet<LoweredSvModuleKey>,
) -> Result<(), ParserError> {
    if complete.contains(key) {
        return Ok(());
    }
    if !active.insert(key.clone()) {
        return Err(ParserError::unsupported(
            sv::SV_FRONTEND_TRACKING_ISSUE,
            LoweringPhase::SimulatorParser,
            "recursive systemverilog module instantiation",
            key.name.clone(),
            None,
        ));
    }
    let module_id = module_ids
        .get(key)
        .copied()
        .ok_or_else(|| unsupported_sv_instance(key.name.clone()))?;
    let module = lowered_modules
        .get(&module_id)
        .ok_or_else(|| unsupported_sv_instance(key.name.clone()))?;
    for instance in &module.instances {
        validate_sv_module_graph(
            &LoweredSvModuleKey::instance_key(instance),
            module_ids,
            lowered_modules,
            active,
            complete,
        )?;
    }
    active.remove(key);
    complete.insert(key.clone());
    Ok(())
}

/// The value, type and pattern parameter bindings of specialization `key`.
/// Type bindings are already resolved in the caller scope.
#[allow(clippy::type_complexity)]
fn specialization_overrides(
    module: &AnalyzedSvModule,
    key: &LoweredSvModuleKey,
) -> Result<
    (
        HashMap<String, sv::ir::ConstExpr>,
        Vec<(String, sv::ast::Type)>,
        Vec<(String, sv::ast::BoundPattern)>,
    ),
    sv::AnalyzerError,
> {
    for parameter in &key.parameter_overrides {
        if parameter.value.is_none()
            && parameter.bound_type.is_none()
            && parameter.bound_pattern.is_none()
        {
            let original = module.packages.authored_module_name(&module.name);
            if !module
                .parsed()
                .has_overridable_module_parameter(original, &parameter.name)
            {
                return Err(sv::AnalyzerError::Parse(format!(
                    "module `{original}` has no overridable parameter `{}`",
                    parameter.name
                )));
            }
        }
    }
    let overrides = evaluated_parameter_overrides(&key.parameter_overrides)?;
    let types = key
        .parameter_overrides
        .iter()
        .filter_map(|parameter| Some((parameter.name.clone(), parameter.bound_type.clone()?)))
        .collect();
    let patterns = key
        .parameter_overrides
        .iter()
        .filter_map(|parameter| Some((parameter.name.clone(), parameter.bound_pattern.clone()?)))
        .collect();
    Ok((overrides, types, patterns))
}

/// Analyze specialization `key` of `module` with its resolved hierarchical
/// names and the access rights of those names.
pub(super) fn analyze_specialization(
    module: &AnalyzedSvModule,
    design: &mut sv::Design,
    key: &LoweredSvModuleKey,
    hierarchy: sv::ast::ResolvedHierarchy<'_>,
    access: sv::ast::HierarchicalAccess<'_>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) -> Result<sv::Ir, sv::AnalyzerError> {
    #[cfg(test)]
    tests::record_analysis(key);
    let (overrides, type_overrides, pattern_overrides) = specialization_overrides(module, key)?;
    let analyzed = module.parsed().analyze_module_in_scope(
        &module.name,
        &overrides,
        &type_overrides,
        &pattern_overrides,
        &module.interfaces,
        &module.packages,
        design,
        key.enclosing.as_deref(),
        Some((hierarchy, access)),
    );
    if let Err(error) = &analyzed {
        // Elaboration warnings/info attached to an error keep deferred `%m`
        // placeholders until the caller binds the concrete instance path,
        // after which `append_error_warnings` records them.
        warnings.extend(
            crate::warning::analyzer_warnings(error.warnings()).filter(|(kind, _)| {
                !matches!(
                    kind,
                    crate::FrontendWarningKind::ElaborationWarning { .. }
                        | crate::FrontendWarningKind::ElaborationInfo { .. }
                )
            }),
        );
    }
    let ir = analyzed?;
    warnings.extend(crate::warning::analyzer_warnings(ir.warnings()));
    Ok(ir)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn specialize_module(
    module: &AnalyzedSvModule,
    design: &mut sv::Design,
    key: &LoweredSvModuleKey,
    four_state: bool,
    ff_parts: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    level_lists: LevelLists<'_>,
    hierarchical: HierarchicalNames<'_>,
    owned_analysis: Option<sv::Ir>,
) -> Result<LoweredSvModule, sv::AnalyzerError> {
    let prepared = prepare_specialization(
        module,
        design,
        key,
        four_state,
        ff_parts,
        warnings,
        level_lists,
        hierarchical,
        owned_analysis,
    )?;
    let mut report = None;
    let lowered = lower_specialization(prepared, warnings, &mut report);
    if let (Some(lines), Some(path)) = (&report, hierarchical.recursion_report) {
        recursion::append_lines(lines, path);
    }
    lowered
}

/// The analysis a specialization is lowered from (see
/// [`PreparedSpecialization`]).
enum SpecializedSource<'a> {
    /// The module of an analysis shared with other lowerings.
    Shared(&'a sv::ir::Module),
    /// An analysis of the module's own, kept whole for the recursion report
    /// after a failed lowering.
    Reported(sv::Ir),
    /// The module of an analysis of its own.
    Owned(Box<sv::ir::Module>),
}

/// What [`lower_specialization`] lowers a specialization from: its analysis
/// and what lowering reads of the analyzed module and the packages, made by
/// [`prepare_specialization`] on the calling thread, which may analyze it.
/// Lowering needs nothing else of the analysis, so it can run on any
/// thread.
pub(super) struct PreparedSpecialization<'a> {
    name: String,
    source: SpecializedSource<'a>,
    implicit_nets_allowed: bool,
    interface_member_paths: &'a HashMap<String, sv::InterfaceMemberPath>,
    key: &'a LoweredSvModuleKey,
    four_state: bool,
    ff_parts: bool,
    level_lists: LevelLists<'a>,
    hierarchical: HierarchicalNames<'a>,
    /// The packages whose state modules may call the root's units (see
    /// `out_of_line::Home`), for the root.
    scope_callers: Option<Vec<String>>,
    time_precision: Result<celox_design::TimePrecision, sv::AnalyzerError>,
    time_scale: Result<celox_design::TimeScale, sv::AnalyzerError>,
}

impl PreparedSpecialization<'_> {
    /// How large lowering the specialization is: the subroutines of its
    /// module, which a class library brings by the thousand.
    pub(super) fn size(&self) -> usize {
        match &self.source {
            SpecializedSource::Shared(module) => module.subroutines().len(),
            SpecializedSource::Reported(ir) => ir
                .modules()
                .iter()
                .find(|candidate| candidate.name() == self.name)
                .map_or(0, |module| module.subroutines().len()),
            SpecializedSource::Owned(module) => module.subroutines().len(),
        }
    }
}

/// The analysis of specialization `key` of `module`, analyzing it now when
/// neither `hierarchical` nor `owned_analysis` has it, with what lowering it
/// reads of `module` and its packages (see [`lower_specialization`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_specialization<'a>(
    module: &'a AnalyzedSvModule,
    design: &mut sv::Design,
    key: &'a LoweredSvModuleKey,
    four_state: bool,
    ff_parts: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    level_lists: LevelLists<'a>,
    hierarchical: HierarchicalNames<'a>,
    owned_analysis: Option<sv::Ir>,
) -> Result<PreparedSpecialization<'a>, sv::AnalyzerError> {
    #[cfg(test)]
    tests::record_specialization(key, level_lists);
    let unsupported = || sv::AnalyzerError::Unsupported(format!("module `{}`", module.name));
    fn find<'i>(ir: &'i sv::Ir, name: &str) -> Option<&'i sv::ir::Module> {
        ir.modules()
            .iter()
            .find(|candidate| candidate.name() == name)
    }
    let source = match (hierarchical.analyzed, owned_analysis) {
        (Some(ir), _) => {
            warnings.extend(crate::warning::analyzer_warnings(ir.warnings()));
            SpecializedSource::Shared(find(ir, &module.name).ok_or_else(unsupported)?)
        }
        (None, Some(ir)) if hierarchical.recursion_report.is_some() => {
            warnings.extend(crate::warning::analyzer_warnings(ir.warnings()));
            find(&ir, &module.name).ok_or_else(unsupported)?;
            SpecializedSource::Reported(ir)
        }
        (None, owned_analysis) => {
            let ir = match owned_analysis {
                Some(ir) => ir,
                None => {
                    let mut ir = analyze_specialization(
                        module,
                        design,
                        key,
                        sv::ast::ResolvedHierarchy {
                            objects: sv::ast::HierarchicalObjects {
                                signals: hierarchical.signals,
                                ..Default::default()
                            },
                            forced: hierarchical.forced,
                            local_calls: &[],
                        },
                        hierarchical.access,
                        warnings,
                    )?;
                    match hierarchical.instances {
                        Instances::Known(expansion) => ir.expand_instances(expansion),
                        // Discovery is not simulated: no instance is known,
                        // nor an override the design exports.
                        Instances::Discovery => ir.expand_instances(
                            &sv::ir::InstanceExpansion::new(&HashMap::default(), &[]),
                        ),
                    }
                    ir
                }
            };
            warnings.extend(crate::warning::analyzer_warnings(ir.warnings()));
            SpecializedSource::Owned(Box::new(
                ir.into_modules()
                    .into_iter()
                    .find(|candidate| candidate.name() == module.name)
                    .ok_or_else(unsupported)?,
            ))
        }
    };
    // The packages whose state modules may call the root's units: those
    // that keep time as the root does (see `out_of_line::Home`).
    let scope_callers = hierarchical.home.then(|| {
        let time_scale = scope_time_scale(&module.packages, &module.name).ok();
        let mut callers: Vec<String> = module
            .packages
            .names()
            .filter(|package| scope_time_scale(&module.packages, package).ok() == time_scale)
            .map(str::to_string)
            .collect();
        callers.sort_unstable();
        callers
    });
    Ok(PreparedSpecialization {
        name: module.name.clone(),
        source,
        implicit_nets_allowed: module.implicit_nets_allowed,
        interface_member_paths: &module.interface_member_paths,
        key,
        four_state,
        ff_parts,
        level_lists,
        hierarchical,
        scope_callers,
        time_precision: celox_design::TimePrecision::try_from(
            module.packages.global_time_precision(),
        )
        .map_err(|reason| sv::AnalyzerError::Unsupported(reason.to_string())),
        time_scale: scope_time_scale(&module.packages, &module.name),
    })
}

/// Lower a specialization [`prepare_specialization`] prepared. When the
/// lowering fails and a recursion report is asked for, `report` gets the
/// report lines of the graph recorded up to the error, for the caller to
/// append (see `recursion::append_lines`).
pub(super) fn lower_specialization(
    prepared: PreparedSpecialization<'_>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    report: &mut Option<Vec<String>>,
) -> Result<LoweredSvModule, sv::AnalyzerError> {
    let PreparedSpecialization {
        name,
        source,
        implicit_nets_allowed,
        interface_member_paths,
        key,
        four_state,
        ff_parts,
        level_lists,
        hierarchical,
        scope_callers,
        time_precision,
        time_scale,
    } = prepared;
    // The module lowered, and the same module when the recursion report
    // needs it after a failed lowering (it keeps the shared analysis then).
    let (specialized, reported): (
        std::borrow::Cow<'_, sv::ir::Module>,
        Option<&sv::ir::Module>,
    ) = match &source {
        SpecializedSource::Shared(module) => (std::borrow::Cow::Borrowed(*module), Some(*module)),
        SpecializedSource::Reported(ir) => {
            let module = ir
                .modules()
                .iter()
                .find(|candidate| candidate.name() == name)
                .expect("prepared with the module");
            (std::borrow::Cow::Borrowed(module), Some(module))
        }
        SpecializedSource::Owned(_) => {
            let SpecializedSource::Owned(module) = source else {
                unreachable!()
            };
            return lower_specialized(
                std::borrow::Cow::Owned(*module),
                None,
                &name,
                implicit_nets_allowed,
                interface_member_paths,
                key,
                four_state,
                ff_parts,
                level_lists,
                hierarchical,
                scope_callers,
                time_precision,
                time_scale,
                warnings,
                report,
            );
        }
    };
    lower_specialized(
        specialized,
        reported,
        &name,
        implicit_nets_allowed,
        interface_member_paths,
        key,
        four_state,
        ff_parts,
        level_lists,
        hierarchical,
        scope_callers,
        time_precision,
        time_scale,
        warnings,
        report,
    )
}

/// [`lower_specialization`] of the module `specialized`, with `reported`
/// for the recursion report after a failed lowering.
#[allow(clippy::too_many_arguments)]
fn lower_specialized(
    specialized: std::borrow::Cow<'_, sv::ir::Module>,
    reported: Option<&sv::ir::Module>,
    name: &str,
    implicit_nets_allowed: bool,
    interface_member_paths: &HashMap<String, sv::InterfaceMemberPath>,
    key: &LoweredSvModuleKey,
    four_state: bool,
    ff_parts: bool,
    level_lists: LevelLists<'_>,
    hierarchical: HierarchicalNames<'_>,
    scope_callers: Option<Vec<String>>,
    time_precision: Result<celox_design::TimePrecision, sv::AnalyzerError>,
    time_scale: Result<celox_design::TimeScale, sv::AnalyzerError>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    report: &mut Option<Vec<String>>,
) -> Result<LoweredSvModule, sv::AnalyzerError> {
    // Coercion applies to connections between nets, never to a host input.
    let specialized = if !hierarchical.home
        && let Some(coerced) = specialized.coerce_driven_input_nets()
    {
        std::borrow::Cow::Owned(coerced)
    } else {
        specialized
    };
    // Each module may store or wait on a watched property.
    let own;
    let properties = if matches!(hierarchical.instances, Instances::Discovery) {
        let mut keys = hierarchical.properties.clone();
        ff::watched_properties(&specialized, &mut keys);
        own = keys;
        &own
    } else {
        hierarchical.properties
    };
    let specialized = if properties.is_empty() {
        specialized
    } else {
        std::borrow::Cow::Owned(specialized.into_owned().with_shared_variables(
            ff::PROPERTY_CHANGES,
            &property_change_names(properties),
            ff::PROPERTY_CHANGES_WIDTH,
        ))
    };
    // Every module shares the format of `%t` of a design that calls
    // `$timeformat`; discovery sees whether this module does.
    let specialized = if hierarchical.time_format
        || (matches!(hierarchical.instances, Instances::Discovery)
            && ff::calls_time_format(&specialized))
    {
        std::borrow::Cow::Owned(specialized.into_owned().with_shared_variables(
            ff::TIME_FORMAT,
            &[ff::TIME_FORMAT.to_string()],
            celox_design::time_format::WIDTH,
        ))
    } else {
        specialized
    };
    let force_signals = &key.force_signals;
    let local_forces = force_signals
        .iter()
        .map(|path| {
            interface_member_paths
                .iter()
                .find(|(_, segments)| segments.segments.join(".") == *path)
                .map_or_else(|| path.clone(), |(flat, _)| flat.clone())
        })
        .collect::<Vec<_>>();
    // The out-of-line functions are kept with the call graph, which every
    // lowering of the module's processes already receives. A function unit
    // must not store into storage whose stores assembly instruments
    // (`SimModule::instrumented_storage`), which the module's source shows
    // before it is lowered; waits and domains of other modules may watch
    // what hierarchical names reach.
    let mut calls = Some(recursion::CallGraph::new(
        hierarchical.force_out_of_line,
        hierarchical.recursion_report.is_some(),
    ));
    if let Some(functions) = calls.as_mut().and_then(|graph| graph.out_of_line.as_mut()) {
        functions.foreign = hierarchical.shared.foreign_references.clone();
        if let Some(callers) = scope_callers {
            functions.scope_callers = callers;
        }
    }
    let lowered = lower_module(
        specialized,
        four_state,
        implicit_nets_allowed,
        ff_parts,
        hierarchical.next_state,
        warnings,
        &local_forces,
        &key.defparams,
        level_lists,
        hierarchical.foreign_writes,
        interface_member_paths,
        hierarchical.shared,
        hierarchical.same_instance_aliased,
        hierarchical.same_instance_alias_groups,
        calls.as_mut(),
    );
    let mut lowered = match (lowered, &calls, hierarchical.recursion_report, reported) {
        (Ok(lowered), _, _, _) => lowered,
        // Report the graph recorded up to the error.
        (Err(error), Some(graph), Some(_), Some(specialized)) => {
            *report = Some(recursion::report(specialized, graph));
            return Err(error);
        }
        (Err(error), ..) => return Err(error),
    };
    lowered.calls = calls;
    propagate_force_signals(&mut lowered.instances, force_signals);
    let _ = name;
    lowered.sim_module.time_precision = Some(time_precision?);
    lowered.sim_module.time_scale = time_scale?;
    Ok(lowered)
}

/// The hierarchical name at which the analysis of a module failed, which
/// needs the specialized hierarchy below it: its components, and the
/// interface instance of the module whose body has it, if one does.
pub(super) fn unresolved_name(
    error: &sv::AnalyzerError,
) -> Option<(&[String], Option<&sv::InterfaceBodyScope>)> {
    match error {
        sv::AnalyzerError::HierarchicalReference {
            components,
            interface,
            ..
        } => Some((components, interface.as_deref())),
        sv::AnalyzerError::WithWarnings { error, .. }
        | sv::AnalyzerError::WithLocation { error, .. } => unresolved_name(error),
        _ => None,
    }
}

/// Whether `error` stops an analysis that the elaborated hierarchy lets go
/// on: a hierarchical name, or a call of a task or function through a
/// virtual interface whose hierarchical names each instance resolves (see
/// [`sv::AnalyzerError::VirtualInterfaceOutward`]).
pub(super) fn waits_for_hierarchy(error: &sv::AnalyzerError) -> bool {
    match error {
        sv::AnalyzerError::VirtualInterfaceOutward { .. } => true,
        sv::AnalyzerError::WithWarnings { error, .. }
        | sv::AnalyzerError::WithLocation { error, .. } => waits_for_hierarchy(error),
        error => unresolved_name(error).is_some(),
    }
}

/// Hand each instance the force targets of `force_signals` below it.
pub(super) fn propagate_force_signals(
    instances: &mut [LoweredSvInstance],
    force_signals: &[String],
) {
    for instance in instances {
        let name = if let Some(index) = instance.element_index() {
            celox_frontend_core::InstancePath::element_name(&instance.instance_name, index)
        } else {
            instance.instance_name.clone()
        };
        let prefix = format!("{name}.");
        instance.force_signals = force_signals
            .iter()
            .filter_map(|path| path.strip_prefix(&prefix).map(str::to_string))
            .collect();
    }
}

/// The declarations and instances of specialization `key`.
pub(super) fn specialize_module_declarations(
    module: &AnalyzedSvModule,
    design: &mut sv::Design,
    key: &LoweredSvModuleKey,
) -> Result<hierarchy::ElaboratedModule, sv::AnalyzerError> {
    let (overrides, type_overrides, pattern_overrides) = specialization_overrides(module, key)?;
    let ir = module.parsed().analyze_module_in_scope(
        &module.name,
        &overrides,
        &type_overrides,
        &pattern_overrides,
        &module.interfaces,
        &module.packages,
        design,
        key.enclosing.as_deref(),
        None,
    )?;
    let specialized = ir
        .modules()
        .iter()
        .find(|candidate| candidate.name() == module.name)
        .ok_or_else(|| sv::AnalyzerError::Unsupported(format!("module `{}`", module.name)))?;
    hierarchy::ElaboratedModule::from_declarations(specialized, key)
}

pub(super) fn scope_time_scale(
    packages: &sv::Packages,
    name: &str,
) -> Result<celox_design::TimeScale, sv::AnalyzerError> {
    let Some((unit, precision)) = packages.scope_time_scale(name) else {
        return Ok(celox_design::TimeScale::default());
    };
    let convert = |exponent: i32| {
        celox_design::TimePrecision::try_from(exponent)
            .map_err(|reason| sv::AnalyzerError::Unsupported(reason.to_string()))
    };
    Ok(celox_design::TimeScale {
        unit: convert(unit)?,
        precision: convert(precision)?,
    })
}
