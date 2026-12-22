//! Package variables: the state modules of packages and their bindings.

use super::*;

/// Report the warnings of analyzing the packages the modules share, before
/// lowering a module can fail.
pub(super) fn package_warnings(
    analyzed: &HashMap<String, AnalyzedSvModule>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) {
    if let Some(module) = analyzed.values().next() {
        warnings.extend(crate::warning::analyzer_warnings(
            module.packages.warnings(),
        ));
    }
}

/// The packages that declare variables, lowered as the modules of their one
/// instance each, numbered from `first`.
/// The state modules of the packages, with what lowering them reads of the
/// analysis of the packages, so that the analysis can be released before
/// they are lowered (see [`lower_package_states`]).
pub(super) struct PackageStates {
    /// Each state module in lowering order, with its time scale.
    states: Vec<(
        sv::ir::Module,
        Result<celox_design::TimeScale, sv::AnalyzerError>,
    )>,
    global_precision: i32,
}

pub(super) fn package_states(
    packages: &sv::Packages,
    design: &sv::Design,
    properties: &BTreeSet<u32>,
    time_format: bool,
    instances: &sv::ir::InstanceExpansion<'_>,
) -> PackageStates {
    let mut states = packages.specialized_state_modules(design);
    // Their initializers may reach interface instances through virtual
    // interfaces, as modules do.
    for state in &mut states {
        state.expand_instances(instances);
    }
    let states = shared_package_states(states, &property_change_names(properties), time_format);
    PackageStates {
        states: states
            .into_iter()
            .map(|module| {
                let time_scale = scope_time_scale(packages, module.name());
                (module, time_scale)
            })
            .collect(),
        global_precision: packages.global_time_precision(),
    }
}

/// What lowering one package state module made: the warnings and the
/// recursion report lines it gave, which [`lower_package_states`] passes on
/// in the order of the modules, and the module or the error.
struct PackageLowering {
    warnings: Vec<crate::warning::PendingWarning>,
    report: Option<Vec<String>>,
    lowered: Result<(String, ModuleId, LoweredSvModule), sv::AnalyzerError>,
}

/// Each state module is lowered on its own, on up to `workers` threads, the
/// largest first.
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_package_states(
    states: PackageStates,
    workers: usize,
    first: usize,
    four_state: bool,
    ff_parts: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    force_out_of_line: bool,
    recursion_report: Option<&Path>,
    home: Option<std::sync::Arc<out_of_line::Home>>,
    identities: Option<&staging::Identities>,
    event_inputs: Option<&event_inputs::Inputs>,
) -> Result<Vec<(String, ModuleId, LoweredSvModule)>, sv::AnalyzerError> {
    let PackageStates {
        states,
        global_precision,
    } = states;
    // Each module is lowered on its own; what they give is passed on in
    // their order, up to the first that fails, as lowering them one after
    // another would. The largest start first: a package of a class library
    // such as UVM carries thousands of subroutines.
    if let Some(ids) = identities
        && ids.packages.len() != states.len()
    {
        return Err(sv::AnalyzerError::Unsupported(
            "inconsistent package declarations".into(),
        ));
    }
    let mut order = (0..states.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(states[index].0.subroutines().len()));
    let lowerings = celox_frontend_core::tasks::run_owned::<_, _, std::convert::Infallible>(
        states,
        &order,
        workers,
        |index, (module, time_scale)| {
            let mut warnings = Vec::new();
            let mut report = None;
            let lowered = lower_package_state(
                module,
                time_scale,
                identities.map_or_else(|| ModuleId(first + index), |ids| ids.packages[index].0),
                four_state,
                ff_parts,
                global_precision,
                &mut warnings,
                force_out_of_line,
                recursion_report.is_some().then_some(&mut report),
                home.as_ref(),
                identities,
                event_inputs,
            );
            Ok(PackageLowering {
                warnings,
                report,
                lowered,
            })
        },
    )
    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    let Ok(lowerings) = lowerings;
    let mut lowered = Vec::with_capacity(lowerings.len());
    for lowering in lowerings {
        warnings.extend(lowering.warnings);
        if let (Some(lines), Some(path)) = (&lowering.report, recursion_report) {
            recursion::append_lines(lines, path);
        }
        lowered.push(lowering.lowered?);
    }
    Ok(lowered)
}

/// Lower the state `module` of a package as the module `id`, with the
/// recursion report lines of its call graph in `report` when one is asked
/// for.
#[allow(clippy::too_many_arguments)]
fn lower_package_state(
    module: sv::ir::Module,
    time_scale: Result<celox_design::TimeScale, sv::AnalyzerError>,
    id: ModuleId,
    four_state: bool,
    ff_parts: bool,
    global_precision: i32,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    force_out_of_line: bool,
    report: Option<&mut Option<Vec<String>>>,
    home: Option<&std::sync::Arc<out_of_line::Home>>,
    identities: Option<&staging::Identities>,
    event_inputs: Option<&event_inputs::Inputs>,
) -> Result<(String, ModuleId, LoweredSvModule), sv::AnalyzerError> {
    let continuation = identities.map(|ids| ids.published(id)).transpose()?;
    let name = module.name().to_string();
    // The subroutines that the package's initializers call go out of
    // line as a module's do, recursive ones included.
    let mut calls = Some(recursion::CallGraph::new(
        force_out_of_line,
        report.is_some(),
    ));
    // And call the root's functions instead where they serve (see
    // `out_of_line::Home`), when the two keep time alike.
    if let (Some(home), Ok(time_scale), Some(functions)) = (
        home,
        &time_scale,
        calls.as_mut().and_then(|graph| graph.out_of_line.as_mut()),
    ) && home.time_scale == *time_scale
    {
        functions.home = Some(out_of_line::HomeLink::new(
            std::sync::Arc::clone(home),
            &name,
        ));
    }
    let report_source = report.is_some().then(|| module.clone());
    let lowered = lower_module(
        std::borrow::Cow::Owned(module),
        four_state,
        true,
        ff_parts,
        NextStateOptions::default(),
        warnings,
        &[],
        &[],
        LevelLists::Processes,
        &HashMap::default(),
        &HashMap::default(),
        SharedAlways {
            continuation,
            event_inputs: event_inputs
                .map_or(event_inputs::Shared::Local, |inputs| inputs.package(&name)),
            ..Default::default()
        },
        &HashSet::default(),
        &[],
        calls.as_mut(),
    );
    if let (Some(graph), Some(report), Some(module)) = (&calls, report, &report_source) {
        *report = Some(recursion::report(module, graph));
    }
    let mut lowered = lowered?;
    if let Some(functions) = calls.as_mut().and_then(|graph| graph.out_of_line.as_mut()) {
        out_of_line::attach_functions(&mut lowered.sim_module, functions);
        // The variables that name those of the root's function
        // sites (see `ProcModule::list_home_sites`).
        if let Some(link) = &functions.home {
            for (own, target) in &link.bound {
                match target {
                    out_of_line::Mirror::Home(id) => {
                        lowered.sim_module.hierarchical_bindings.insert(
                            *own,
                            celox_frontend_core::symbolic::artifact::HierarchicalBinding {
                                start: celox_frontend_core::symbolic::artifact::HierarchicalStart::Root,
                                path: Vec::new(),
                                targets: vec![(link.home.module, *id)],
                            },
                        );
                    }
                    out_of_line::Mirror::Package(package, variable) => lowered
                        .package_variables
                        .push((*own, package.clone(), variable.clone())),
                }
            }
        }
    }
    lowered.sim_module.time_precision = Some(
        celox_design::TimePrecision::try_from(global_precision)
            .map_err(|reason| sv::AnalyzerError::Unsupported(reason.to_string()))?,
    );
    lowered.sim_module.time_scale = time_scale?;
    // Declaration initializers run before every `initial` block
    // (IEEE 1800-2023 6.8, 10.5): one that is not folded into an
    // initial value runs as a declaration initializer, and any other
    // process would run among the `initial` blocks.
    if lowered
        .sim_module
        .processes
        .iter()
        .any(|process| process.slots.kind != celox_design::ProcessKind::Initializer)
    {
        return Err(sv::AnalyzerError::Unsupported(format!(
            "package variable initializer that is not constant in package `{name}`"
        )));
    }
    if continuation.is_some() {
        // A package initializer can enter code with suspended descendants
        // just like a module process. Publish the same execution metadata.
        lowered.calls = calls;
    }
    Ok((name, id, lowered))
}

/// Add the keys of the class properties that the level waits of the state
/// modules of `packages` read to `keys` (see `ff::watched_properties`).
pub(super) fn package_watched_properties(
    packages: &sv::Packages,
    design: &sv::Design,
    keys: &mut BTreeSet<u32>,
) {
    for state in packages.specialized_state_modules_unordered(design) {
        ff::watched_properties(state, keys);
    }
}

/// Whether a state module of `packages` calls `$timeformat` (see
/// `ff::TIME_FORMAT`).
pub(super) fn packages_call_time_format(packages: &sv::Packages, design: &sv::Design) -> bool {
    packages
        .specialized_state_modules_unordered(design)
        .any(ff::calls_time_format)
}

/// The names of the change counts of the class properties with keys
/// `properties` (see `ff::property_changes`).
pub(super) fn property_change_names(properties: &BTreeSet<u32>) -> Vec<String> {
    properties
        .iter()
        .map(|&key| ff::property_changes(key))
        .collect()
}

/// Bind each variable that denotes a package variable to the variable of
/// the package's module, in the modules and in the package modules.
pub(super) fn bind_package_variables<'a>(
    modules: &mut HashMap<ModuleId, SimModule>,
    lowered: impl Iterator<Item = (ModuleId, &'a LoweredSvModule)>,
    packages: &'a [(String, ModuleId, LoweredSvModule)],
) -> Result<(), sv::AnalyzerError> {
    let target = |package: &str, variable: &str| {
        let (_, module_id, state) = packages
            .iter()
            .find(|(name, ..)| name == package)
            .ok_or_else(|| sv::AnalyzerError::UnknownPackage {
                name: package.to_string(),
            })?;
        let var_id = state.signal_names.get(variable).copied().ok_or_else(|| {
            sv::AnalyzerError::UnknownPackageItem {
                package: package.to_string(),
                name: variable.to_string(),
            }
        })?;
        Ok::<_, sv::AnalyzerError>(PackageBinding {
            package: *module_id,
            var_id,
            // Any process can update the design-wide time format or wake
            // waiters on a property. Only the internal state is shared.
            simulator_state: matches!(
                package,
                sv::ASSERTION_CONTROL_PACKAGE | ff::TIME_FORMAT | ff::PROPERTY_CHANGES
            ),
        })
    };
    let mut bindings = Vec::new();
    for (module_id, module) in lowered.chain(
        packages
            .iter()
            .map(|(_, module_id, state)| (*module_id, state)),
    ) {
        for (var_id, package, variable) in &module.package_variables {
            if module.variables[var_id].domain_kind != DomainKind::Other {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "package variable `{package}::{variable}` used as a clock or reset"
                )));
            }
            bindings.push((module_id, *var_id, target(package, variable)?));
        }
    }
    for (module_id, var_id, binding) in bindings {
        if let Some(module) = modules.get_mut(&module_id) {
            module.package_bindings.insert(var_id, binding);
        }
    }
    Ok(())
}

pub(super) fn share_time_format(mut states: Vec<sv::ir::Module>) -> Vec<sv::ir::Module> {
    let names = [ff::TIME_FORMAT.to_string()];
    let width = celox_design::time_format::WIDTH;
    states = states
        .into_iter()
        .map(|state| state.with_shared_variables(ff::TIME_FORMAT, &names, width))
        .collect();
    states.push(sv::ir::Module::shared_variables(
        ff::TIME_FORMAT,
        &names,
        width,
    ));
    states
}

/// Construct the same ordered package scopes (including implicit state)
/// before either execution plan assigns the instance and declaration IDs.
pub(super) fn shared_package_states(
    mut states: Vec<sv::ir::Module>,
    names: &[String],
    time_format: bool,
) -> Vec<sv::ir::Module> {
    // The change counts of the watched class properties (see
    // `ff::property_changes`), shared by every module and package, whose
    // initializers may store the properties too.
    if !names.is_empty() {
        states = states
            .into_iter()
            .map(|state| {
                state.with_shared_variables(ff::PROPERTY_CHANGES, names, ff::PROPERTY_CHANGES_WIDTH)
            })
            .collect();
        states.push(sv::ir::Module::shared_variables(
            ff::PROPERTY_CHANGES,
            names,
            ff::PROPERTY_CHANGES_WIDTH,
        ));
    }
    // The format of `%t` of a design that calls `$timeformat` (see
    // `ff::TIME_FORMAT`), which the packages' sites read too.
    if time_format {
        states = share_time_format(states);
    }
    states.sort_by(|left, right| left.name().cmp(right.name()));
    states
}

#[cfg(test)]
mod tests {
    use super::super::{FrontendTraceOptions, schedule_sources_with_options, sv};
    use std::sync::Arc;

    /// The SIR, or the error, and the warnings and recursion report lines of
    /// scheduling `source` with `workers` compile threads.
    fn schedule(source: &str, workers: usize, name: &str) -> (String, String, String) {
        let report = std::env::temp_dir().join(format!(
            "celox-package-states-{}-{name}-{workers}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&report);
        let mut warnings = Vec::new();
        let scheduled = schedule_sources_with_options(
            &[(source, std::path::Path::new("packages.sv"))],
            "Top",
            &[],
            &[],
            &[],
            false,
            &celox_frontend_core::ParallelScheduleOptions {
                compile_workers: workers,
                ..Default::default()
            },
            &FrontendTraceOptions::default(),
            None,
            &mut warnings,
            sv::AnalysisOptions {
                recursion_report: Some(Arc::from(report.as_path())),
                ..sv::AnalysisOptions::default()
            },
        );
        let result = match scheduled {
            Ok(output) => format!("{:?}", output.scheduled.sir),
            Err(error) => format!("error {error:?}"),
        };
        let lines = std::fs::read_to_string(&report).unwrap_or_default();
        let _ = std::fs::remove_file(&report);
        (result, format!("{warnings:?}"), lines)
    }

    /// Lowering the specialized modules and the state modules of the
    /// packages on several threads makes what lowering them one after
    /// another makes: the same SIR, warnings and recursion report.
    #[test]
    fn modules_and_package_states_lower_alike_on_any_number_of_threads() {
        let packages = (0..6)
            .map(|index| {
                format!(
                    "package p{index};
                       int counter = {index};
                       class C{index};
                         static int made = 0;
                         function new(); made = made + 1; endfunction
                         virtual function int value(int n);
                           if (n > 0) return value(n - 1) + {index};
                           return counter;
                         endfunction
                       endclass
                       C{index} first = new();
                       int start = first.value(2);
                     endpackage
                    "
                )
            })
            .collect::<String>();
        let source = format!(
            "{packages}
             module Leaf #(parameter int W = 1)(input logic clk, output int count);
               function automatic int step(int n);
                 if (n > 0) return step(n - 1) + W;
                 return 0;
               endfunction
               always_ff @(posedge clk) count <= count + step(2);
             endmodule
             module Top(input logic clk, output int sum);
               int a, b, c, d;
               Leaf #(1) l1(.clk(clk), .count(a));
               Leaf #(2) l2(.clk(clk), .count(b));
               Leaf #(3) l3(.clk(clk), .count(c));
               Leaf #(4) l4(.clk(clk), .count(d));
               assign sum = p0::start + p1::start + p2::start + p3::start
                 + p4::start + p5::start + a + b + c + d;
             endmodule"
        );
        let sequential = schedule(&source, 1, "ok");
        assert!(!sequential.0.starts_with("error "), "{}", sequential.0);
        assert!(!sequential.2.is_empty(), "no recursion report");
        for workers in [2, 4, 16] {
            assert_eq!(
                schedule(&source, workers, "ok"),
                sequential,
                "{workers} threads"
            );
        }
    }
}
