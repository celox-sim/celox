//! Analysis of the SystemVerilog sources into the modules the lowering specializes.

use super::*;

pub(super) fn analyze_sources(
    sources: &[(&str, &Path)],
    roots: &[&str],
    parsed: Option<Vec<sv::ParsedSource>>,
    analysis_options: sv::AnalysisOptions,
) -> Result<(HashMap<String, AnalyzedSvModule>, HashMap<String, String>), sv::AnalyzerError> {
    analyze_sources_with_requests(
        sources,
        &ExternalHierarchy::default(),
        &[],
        &[],
        Some(roots),
        parsed,
        analysis_options,
    )
}

pub(super) fn analyze_sources_with_requests(
    sources: &[(&str, &Path)],
    foreign: &ExternalHierarchy,
    declarations: &[(&str, &Path)],
    requests: &[SvModuleRequest],
    roots: Option<&[&str]>,
    parsed: Option<Vec<sv::ParsedSource>>,
    analysis_options: sv::AnalysisOptions,
) -> Result<(HashMap<String, AnalyzedSvModule>, HashMap<String, String>), sv::AnalyzerError> {
    if !declarations.is_empty() {
        for parsed in
            sv::ParsedSource::parse_units(sources, analysis_options.first_duplicate_module)?
        {
            if let Some(name) = parsed
                .module_names()
                .iter()
                .find(|name| foreign.roots.contains_key(*name))
            {
                return Err(sv::AnalyzerError::DuplicateModule { name: name.clone() });
            }
        }
    }
    let selected_roots = roots.map(|roots| {
        roots
            .iter()
            .map(|root| {
                requests
                    .iter()
                    .find(|request| request.alias == *root)
                    .map(|request| request.module.as_str())
                    .unwrap_or(root)
            })
            .collect::<Vec<_>>()
    });
    let time_declarations = if declarations.iter().any(|(code, _)| !code.is_empty()) {
        sv::generated_time_declarations_with_options(
            sources,
            selected_roots.as_deref(),
            analysis_options.clone(),
        )?
    } else {
        String::new()
    };
    let declarations = declarations
        .iter()
        .map(|(code, path)| (format!("{time_declarations}{code}"), *path))
        .collect::<Vec<_>>();
    let mut joint_sources = sources.to_vec();
    joint_sources.extend(
        declarations
            .iter()
            .map(|(code, path)| (code.as_str(), *path)),
    );
    let sources = joint_sources.as_slice();
    let bindings = requests
        .iter()
        .map(|request| {
            (
                request.alias.clone(),
                request.module.clone(),
                request.interfaces.clone(),
            )
        })
        .collect::<Vec<_>>();
    // Each step reports its time as a `[analysis]` event, which applications
    // print when they ask for phase timing.
    let mut checkpoint = std::time::Instant::now();
    let mut step = |label: &str| {
        tracing::debug!("[analysis] {label}: {:?}", checkpoint.elapsed());
        checkpoint = std::time::Instant::now();
    };
    // The wrapper's instances represent the explicitly named design tops,
    // not authored instances to which cell selection applies (33.4.1.1).
    let generated_root = if analysis_options.generated_root {
        roots.and_then(|names| names.first().copied())
    } else {
        None
    };
    let parsed = match parsed {
        Some(parsed) => {
            debug_assert!(declarations.is_empty() && parsed.len() == sources.len());
            parsed
        }
        None => sv::ParsedSource::parse_units(sources, analysis_options.first_duplicate_module)?,
    };
    let sources: Vec<_> = parsed
        .into_iter()
        .zip(sources)
        .map(|(mut parsed, (code, path))| {
            if let Some(plan) = &analysis_options.configuration
                && !generated_root
                    .is_some_and(|root| parsed.module_names().iter().any(|name| name == root))
            {
                parsed.bind_configuration(plan)?;
            }
            Ok((std::sync::Arc::new(parsed), *code, *path))
        })
        .collect::<Result<_, sv::AnalyzerError>>()?;
    step("parse");
    let parsed: Vec<&sv::ParsedSource> = sources.iter().map(|(source, ..)| &**source).collect();
    let (mut elaboration, mut interface_member_paths) =
        sv::ParsedSource::plan_interfaces_with_member_paths(&parsed, &bindings)?;
    if let Some(plan) = &analysis_options.configuration {
        plan.specialize_instances(
            &parsed,
            &mut elaboration,
            &mut interface_member_paths,
            generated_root,
        )?;
    }
    step("plan_interfaces");
    let root_names = elaboration.root_names.clone();
    let mut modules = HashMap::default();
    let mut interfaces = sv::ModuleInterfaces::default();
    for (source, _, _) in &sources {
        interfaces.extend(source.module_interfaces().clone());
    }
    for (name, id) in &foreign.roots {
        if interfaces.contains_key(name) && declarations.is_empty() {
            return Err(sv::AnalyzerError::DuplicateModule { name: name.clone() });
        }
        if interfaces.contains_key(name) {
            continue;
        }
        let module = &foreign.modules[id];
        interfaces.insert(
            name.clone(),
            sv::ModuleInterface {
                ports: module
                    .port_order
                    .iter()
                    .map(|id| module.sim_module.variables[id].path.join("."))
                    .collect(),
                parameters: Vec::new(),
            },
        );
    }
    for (alias, module) in &elaboration.modules {
        if alias != &module.original
            && let Some(interface) = interfaces.get(&module.original).cloned()
        {
            interfaces.entry(alias.clone()).or_insert(interface);
        }
    }
    let interfaces = std::sync::Arc::new(interfaces);
    // The interfaces that virtual interface types name, before their
    // instances are known (see `virtual_interfaces`).
    let first_duplicate_module = analysis_options.first_duplicate_module;
    let analysis_options = if analysis_options.virtual_interfaces.is_none() {
        let texts = sources
            .iter()
            .map(|(_, code, path)| (*code, *path))
            .collect::<Vec<_>>();
        sv::AnalysisOptions {
            virtual_interfaces: sv::VirtualInterfaces::declarations_of(
                &texts,
                &parsed,
                &analysis_options,
            )?,
            ..analysis_options
        }
    } else {
        analysis_options
    };
    step("virtual_interface_declarations");
    let package_roots = roots.map(|roots| {
        roots
            .iter()
            .map(|root| {
                root_names
                    .get(*root)
                    .map(|name| {
                        elaboration
                            .modules
                            .get(name)
                            .map_or(name.as_str(), |plan| plan.original.as_str())
                    })
                    .or_else(|| {
                        requests
                            .iter()
                            .find(|request| request.alias == *root)
                            .map(|request| request.module.as_str())
                    })
                    .unwrap_or(root)
            })
            .collect::<Vec<_>>()
    });
    let packages = sv::ParsedSource::analyze_packages_with_plan(
        &parsed,
        package_roots.as_deref(),
        analysis_options,
        Some(&elaboration),
    )?;
    step("analyze_packages");
    for (package, why) in packages.analyzed_again() {
        tracing::debug!("[sv-frontend] package {package} analyzed again instead of linked: {why}");
    }
    if let Some(error) = packages.compilation_unit_illegality() {
        return Err(error.clone());
    }
    let packages = std::sync::Arc::new(packages);
    // A unit with only line and timescale directives uses the default
    // wire rule throughout. If later duplicate declarations are dropped,
    // tracking their names is necessary only when some unit has other
    // directives or macros that might affect net permissions.
    let default_nets = |code: &str| {
        code.split('`')
            .skip(1)
            .all(|s| s.starts_with("timescale ") || s.starts_with("line "))
    };
    let track_duplicates =
        first_duplicate_module && sources.iter().any(|(_, code, _)| !default_nets(code));
    let mut net_declared_modules = HashSet::default();
    for (source, code, path) in &sources {
        let permissions = if track_duplicates {
            sv::source_first_module_implicit_net_permissions(code, path, &mut net_declared_modules)?
        } else if first_duplicate_module || default_nets(code) {
            Vec::new()
        } else {
            sv::source_module_implicit_net_permissions(code, path)?
        };
        let mut implicit_net_permissions = HashMap::default();
        for (name, allowed) in permissions {
            implicit_net_permissions.entry(name).or_insert(allowed);
        }
        let mut module_names = source.module_names().to_vec();
        module_names.extend(
            elaboration
                .modules
                .iter()
                .filter(|(name, plan)| {
                    *name != &plan.original && source.module_names().contains(&plan.original)
                })
                .map(|(name, _)| name.clone()),
        );
        for module_name in module_names {
            if !declarations.is_empty() && foreign.roots.contains_key(&module_name) {
                continue;
            }
            let name = module_name.clone();
            if modules.contains_key(&name) {
                return Err(sv::AnalyzerError::DuplicateModule { name: module_name });
            }
            modules.insert(
                name,
                AnalyzedSvModule {
                    interface_member_paths: interface_member_paths
                        .get(&module_name)
                        .cloned()
                        .unwrap_or_default(),
                    implicit_nets_allowed: implicit_net_permissions
                        .get(
                            elaboration
                                .modules
                                .get(&module_name)
                                .map_or(module_name.as_str(), |plan| plan.original.as_str()),
                        )
                        .copied()
                        .unwrap_or(true),
                    name: module_name,
                    source: source.clone(),
                    interfaces: interfaces.clone(),
                    packages: packages.clone(),
                },
            );
        }
    }
    Ok((modules, root_names))
}
