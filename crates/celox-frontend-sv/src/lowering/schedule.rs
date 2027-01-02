//! Lowering and scheduling of a complete SystemVerilog design.

mod direct_hierarchy;
mod direct_mixed;
pub use direct_mixed::{
    DirectExternalHierarchy, DirectExternalState, DirectSvChild, ForeignDirectLowerer,
    prepare_direct_external_hierarchy, prepare_direct_external_hierarchy_preprocessed,
};

use super::*;
use celox_frontend_core::direct::{Interpretation, Lowered, Plan};

fn bind_direct_events(plan: &mut Plan, mode: Interpretation) -> Option<()> {
    // A host write must wake an edge even before its scalar wire copy
    // settles. With timed processes the copy can be a distinct update.
    let follow = mode == Interpretation::Rtl || plan.processes.is_empty();
    if !plan.instances.is_empty() || follow && !plan.ff.is_empty() && !plan.comb.is_empty() {
        plan.bind_events(follow)?;
    }
    Some(())
}

/// Analyze SystemVerilog sources and lower the selected top through Celox's
/// shared symbolic scheduling pipeline.
pub fn schedule_sources(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, u64)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    warnings: &mut Vec<crate::FrontendWarning>,
) -> Result<ScheduledRtlOutput, FrontendError> {
    schedule_sources_with_options(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        warnings,
        sv::AnalysisOptions::default(),
    )
}

/// Schedule a design with explicit language compatibility options.
#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_options(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, u64)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
) -> Result<ScheduledRtlOutput, FrontendError> {
    schedule_sources_with_force_signals(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        warnings,
        analysis_options,
        &[],
    )
}

/// Schedule with explicitly forceable signal names. Only these objects receive
/// external override inputs; unrelated logic retains its normal optimization.
#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_force_signals(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, u64)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
) -> Result<ScheduledRtlOutput, FrontendError> {
    schedule_sources_with_force_signals_and_latch_policy(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        false,
        warnings,
        analysis_options,
        force_signals,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_latch_policy(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, u64)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
) -> Result<ScheduledRtlOutput, FrontendError> {
    schedule_sources_with_force_signals_and_latch_policy(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        sv::AnalysisOptions::default(),
        &[],
    )
}

/// Schedule with compatibility options, signal overrides, and latch inference.
#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_force_signals_and_latch_policy(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, u64)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
) -> Result<ScheduledRtlOutput, FrontendError> {
    let parameters = parameter_overrides
        .iter()
        .map(|(name, value)| (name.clone(), sv::ir::ConstExpr::Literal(value.to_string())))
        .collect::<Vec<_>>();
    schedule_sources_with_parameter_expressions_and_latch_policy(
        sources,
        top,
        &parameters,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
    )
}

/// Schedule with typed SV constant expressions and strict latch inference.
#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_parameter_expressions(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
) -> Result<ScheduledRtlOutput, FrontendError> {
    schedule_sources_with_parameter_expressions_and_latch_policy(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        false,
        warnings,
        analysis_options,
        force_signals,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn schedule_sources_with_parameter_expressions_and_latch_policy(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
) -> Result<ScheduledRtlOutput, FrontendError> {
    lower_sources(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        || *parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
        Interpretation::Disabled,
    )
    .map(Lowered::scheduled)
}

/// Try a direct plan on the elaborated module before committing to symbolic scheduling.
#[allow(clippy::too_many_arguments)]
pub fn lower_sources(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: impl Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    interpretation: Interpretation,
) -> Result<Lowered<ScheduledRtlOutput>, FrontendError> {
    elaborate_sources(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
        Some(interpretation),
    )
    .map(|program| program.expect("execution requested"))
}

/// Elaborate the selected design through hierarchy, connection and driver
/// validation (IEEE 1800-2023 3.12). With no execution request the result is
/// `None`. Otherwise continue to the requested scheduler or interpreter.
#[allow(clippy::too_many_arguments)]
pub fn elaborate_sources(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: impl Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    execution: Option<Interpretation>,
) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
    elaborate_sources_with_tiering(
        sources,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
        execution,
        None,
    )
}

/// Like [`elaborate_sources_with_tiering`], consuming preprocessed compilation
/// units directly from their token streams without re-lexing or
/// re-preprocessing. Any `extra_sources` (such as a generated multi-top root)
/// are parsed alongside them.
#[allow(clippy::too_many_arguments)]
pub fn elaborate_preprocessed_with_tiering(
    preprocessed: &crate::PreprocessedSv,
    extra_sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: impl Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    execution: Option<Interpretation>,
    tier: Option<&mut dyn TieredCompilation>,
) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
    let mut parsed = preprocessed.parse(analysis_options.first_duplicate_module)?;
    if !extra_sources.is_empty() {
        parsed.extend(sv::ParsedSource::parse_units(
            extra_sources,
            analysis_options.first_duplicate_module,
        )?);
    }
    elaborate_inner_with_tiering(
        extra_sources,
        Some(preprocessed),
        Some(parsed),
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
        execution,
        tier,
    )
}

/// Like [`elaborate_sources`], optionally publishing a direct plan before
/// scheduling the same elaboration. A receiver that finishes before
/// scheduling releases the elaboration and this call returns `Ok(None)`.
#[allow(clippy::too_many_arguments)]
pub fn elaborate_sources_with_tiering(
    sources: &[(&str, &Path)],
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: impl Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    execution: Option<Interpretation>,
    tier: Option<&mut dyn TieredCompilation>,
) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
    elaborate_inner_with_tiering(
        sources,
        None,
        None,
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        parallel,
        trace_options,
        trace,
        allow_inferred_latches,
        warnings,
        analysis_options,
        force_signals,
        execution,
        tier,
    )
}

#[allow(clippy::too_many_arguments)]
fn elaborate_inner_with_tiering(
    sources: &[(&str, &Path)],
    preprocessed: Option<&crate::PreprocessedSv>,
    pre_parsed: Option<Vec<sv::ParsedSource>>,
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: impl Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::FrontendWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    execution: Option<Interpretation>,
    mut tier: Option<&mut dyn TieredCompilation>,
) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
    let mut published = false;
    let mut found = Vec::new();
    let mut trace = trace;
    // The scan of the constant calls of the sources does not see the
    // overrides a caller supplies: one that calls a function lowers them all
    // for constant evaluation.
    let mut analysis_options = analysis_options;
    if parameter_overrides
        .iter()
        .any(|(_, value)| value.calls_subroutine())
    {
        analysis_options.lower_all_constant_functions = true;
    }
    let retry_options =
        (!analysis_options.lower_all_constant_functions).then(|| sv::AnalysisOptions {
            lower_all_constant_functions: true,
            ..analysis_options.clone()
        });
    let mut scheduled = schedule_sources_collecting(
        sources,
        pre_parsed.clone(),
        top,
        parameter_overrides,
        ignored_loops,
        true_loops,
        four_state,
        &parallel,
        trace_options,
        trace.as_deref_mut(),
        allow_inferred_latches,
        &mut found,
        analysis_options,
        force_signals,
        execution,
        &mut tier,
        &mut published,
    );
    // The analysis lowers for constant evaluation only the functions the
    // scan of the sources finds constant expressions may call. Were a
    // failure caused by a function it missed, the design is analyzed again
    // with every function lowered, which costs time but gives the result
    // without the scan, and the miss is reported.
    if !published
        && let (Err(error), Some(retry_options)) = (&scheduled, retry_options)
        && !matches!(error, FrontendError::Analyzer(err) if err.is_elaboration_failure())
    {
        let error = error.to_string();
        let mut retried = Vec::new();
        if let Some(trace) = trace.as_deref_mut() {
            *trace = FrontendTrace::default();
        }
        scheduled = schedule_sources_collecting(
            sources,
            pre_parsed,
            top,
            parameter_overrides,
            ignored_loops,
            true_loops,
            four_state,
            &parallel,
            trace_options,
            trace,
            allow_inferred_latches,
            &mut retried,
            retry_options,
            force_signals,
            execution,
            &mut tier,
            &mut published,
        );
        if scheduled.is_ok() {
            retried.push((
                crate::FrontendWarningKind::ConstantCallScanMiss { error },
                None,
            ));
        }
        found = retried;
    }
    append_error_warnings(&scheduled, &mut found);
    crate::warning::append_unique_warnings_with_preprocessed(
        sources,
        preprocessed,
        warnings,
        found,
    );
    scheduled
}

fn child_instance_path(parent_path: &str, instance: &LoweredSvInstance) -> String {
    let segment = match instance.array_index {
        Some(index) => format!("{}[{index}]", instance.instance_name),
        None => instance.instance_name.clone(),
    };
    if parent_path.is_empty() {
        segment
    } else {
        format!("{parent_path}.{segment}")
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_hierarchy_elaboration_warnings(
    module_id: ModuleId,
    instance_path: &str,
    keys: &HashMap<ModuleId, &LoweredSvModuleKey>,
    module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    elaborated: &HashMap<ModuleId, hierarchy::ElaboratedModule>,
    analyses: &HashMap<ModuleId, sv::Ir>,
    discovery_analyses: &HashMap<ModuleId, sv::Ir>,
    visiting: &mut HashSet<ModuleId>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) {
    if !visiting.insert(module_id) {
        return;
    }
    if let Some(key) = keys.get(&module_id)
        && let Some(ir) = analyses
            .get(&module_id)
            .or_else(|| discovery_analyses.get(&module_id))
        && let Some(source) = ir.modules().iter().find(|m| m.name() == key.name)
    {
        warnings.extend(crate::warning::elaboration_warnings(
            source.elaboration_messages(),
            instance_path,
        ));
    }
    if let Some(module) = elaborated.get(&module_id) {
        for instance in module.instances() {
            let child_key = LoweredSvModuleKey::instance_key(instance);
            if let Some(&child_id) = module_ids.get(&child_key) {
                let child_path = child_instance_path(instance_path, instance);
                emit_hierarchy_elaboration_warnings(
                    child_id,
                    &child_path,
                    keys,
                    module_ids,
                    elaborated,
                    analyses,
                    discovery_analyses,
                    visiting,
                    warnings,
                );
            }
        }
    }
    visiting.remove(&module_id);
}

#[allow(clippy::too_many_arguments)]
fn schedule_sources_collecting(
    sources: &[(&str, &Path)],
    pre_parsed: Option<Vec<sv::ParsedSource>>,
    top: &str,
    parameter_overrides: &[(String, sv::ir::ConstExpr)],
    ignored_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )],
    true_loops: &[(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )],
    four_state: bool,
    parallel: &dyn Fn() -> celox_frontend_core::ParallelScheduleOptions,
    trace_options: &FrontendTraceOptions,
    trace: Option<&mut FrontendTrace>,
    allow_inferred_latches: bool,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    analysis_options: sv::AnalysisOptions,
    force_signals: &[String],
    execution: Option<Interpretation>,
    tier: &mut Option<&mut dyn TieredCompilation>,
    published: &mut bool,
) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
    let mut interpretation = execution.unwrap_or(Interpretation::Disabled);
    let frontend_timing = trace_options.phase_timing;
    let mut checkpoint = std::time::Instant::now();
    macro_rules! checkpoint {
        ($label:expr) => {
            if frontend_timing {
                tracing::debug!("[sv-frontend] {}: {:?}", $label, checkpoint.elapsed());
                checkpoint = std::time::Instant::now();
            }
        };
    }
    // The root generated for several tops (23.3.1), which no name includes.
    let hidden_root = analysis_options.generated_root;
    // The tops below it are roots of the design too, which timescale
    // queries such as `$printtimescale(top.u)` name.
    let tops = if hidden_root {
        crate::generated_root_tops(sources, top)
    } else {
        Vec::new()
    };
    let roots: Vec<&str> = std::iter::once(top)
        .chain(tops.iter().map(String::as_str))
        .collect();
    // Both timed paths can keep trivia as spans in one private parse.
    // A staged run still needs the full elaboration for the shared
    // instance and procedure identities, even for a standalone module.
    let parsed = if let Some(pre_parsed) = pre_parsed {
        if interpretation == Interpretation::Timed
            && !hidden_root
            && !analysis_options.shared_always_temporaries
            && pre_parsed.len() == 1
            && analysis_options.configuration.is_none()
            && parameter_overrides.is_empty()
            && force_signals.is_empty()
            && tier.is_none()
        {
            let mut found = direct::Diagnostics::default();
            if let [source] = pre_parsed.as_slice()
                && let Some((module, scale)) = source.flat_module(top, &analysis_options)
                && let Some(mut plan) = direct::lower_flat(
                    &module,
                    four_state,
                    interpretation,
                    allow_inferred_latches,
                    &mut found,
                )
                .and_then(|mut plan| {
                    bind_direct_events(&mut plan, interpretation)?;
                    plan.schedule()
                })
            {
                if !plan.forces.is_empty() {
                    validate_forced_inputs(&module)?;
                }
                warnings.extend(found.warnings);
                plan.precision = scale.precision;
                plan.scale = scale;
                if frontend_timing {
                    tracing::debug!("[sv-frontend] flat module: {:?}", checkpoint.elapsed());
                }
                return Ok(Some(Lowered::Direct(Box::new(plan))));
            }
        }
        Some(pre_parsed)
    } else if interpretation == Interpretation::Timed
        && !hidden_root
        && !analysis_options.shared_always_temporaries
        && sources.len() == 1
        && analysis_options.configuration.is_none()
        && parameter_overrides.is_empty()
        && force_signals.is_empty()
    {
        let (code, path) = sources[0];
        let parsed = vec![sv::ParsedSource::parse_for_execution(
            code,
            path,
            analysis_options.first_duplicate_module,
        )?];
        let mut found = direct::Diagnostics::default();
        if tier.is_none()
            && let [source] = parsed.as_slice()
            && let Some((module, scale)) = source.flat_module(top, &analysis_options)
            && let Some(mut plan) = direct::lower_flat(
                &module,
                four_state,
                interpretation,
                allow_inferred_latches,
                &mut found,
            )
            .and_then(|mut plan| {
                bind_direct_events(&mut plan, interpretation)?;
                plan.schedule()
            })
        {
            if !plan.forces.is_empty() {
                validate_forced_inputs(&module)?;
            }
            warnings.extend(found.warnings);
            plan.precision = scale.precision;
            plan.scale = scale;
            if frontend_timing {
                tracing::debug!("[sv-frontend] flat module: {:?}", checkpoint.elapsed());
            }
            return Ok(Some(Lowered::Direct(Box::new(plan))));
        }
        Some(parsed)
    } else {
        None
    };
    let (mut analyzed, root_names) =
        analyze_sources(sources, &roots, parsed, analysis_options.clone())?;
    checkpoint!("analyze_sources");
    package_warnings(&analyzed, warnings);
    // The specializations that the modules request of package class
    // templates, shared by all of their analyses.
    let mut design = analyzed
        .values()
        .next()
        .map_or_else(sv::Design::default, |module| module.packages.design());
    let authored_top = top;
    let top = root_names
        .get(top)
        .cloned()
        .unwrap_or_else(|| top.to_string());
    let root_key = LoweredSvModuleKey {
        enclosing: None,
        name: top.clone(),
        // A path starts at the top, or below the root of several tops at
        // one of them.
        defparams: Vec::new(),
        force_signals: force_signals
            .iter()
            .filter_map(|path| {
                if hidden_root {
                    Some(path.as_str())
                } else {
                    path.strip_prefix(&format!("{authored_top}."))
                }
            })
            .map(str::to_string)
            .collect(),
        parameter_overrides: parameter_overrides
            .iter()
            .map(|(name, value)| LoweredSvParameterOverride {
                name: name.clone(),
                value: Some(value.clone()),
                bound_type: None,
                bound_pattern: None,
            })
            .collect(),
        interconnect_descriptor: Vec::new(),
        upward_variant: None,
    };
    if !analyzed.contains_key(&top) {
        return Err(sv_top_not_found(top).into());
    }

    let root_id = ModuleId(0);
    let mut module_ids = HashMap::default();
    module_ids.insert(root_key.clone(), root_id);
    let mut specialization_parents = HashMap::default();
    let root_instance_path = if hidden_root {
        String::new()
    } else {
        authored_top.to_string()
    };
    let mut instance_paths = HashMap::default();
    instance_paths.insert(root_key.clone(), root_instance_path.clone());
    let mut queue = vec![root_key.clone()];
    let mut index = 0;
    let mut elaborated = HashMap::default();
    let mut hierarchical_modules = Vec::new();
    // The analyses of the modules that may refer to the instances of virtual
    // interfaces (see `virtual_interfaces`).
    let mut virtual_sources = HashMap::default();
    // These analyses have no unresolved hierarchical names. Retain them until
    // their first final lowering, whose scheduling and foreign-writer context
    // is established below. The cache belongs only to this elaboration attempt.
    let mut discovery_analyses = HashMap::default();
    // Reserve worker discovery for hierarchies with several definitions.
    // Small direct jobs need never probe container CPU quotas.
    let options =
        (analyzed.len() >= 8 && analyzed[&top].packages.independent_modules()).then(parallel);
    let workers = options.as_ref().map_or(1, |p| p.compile_workers);
    let mut results = std::collections::VecDeque::new();
    while index < queue.len() {
        // Only the keys already discovered are independent of the work
        // we are about to do. Bound the number of private type tables
        // kept at once even for a wide fan-out.
        if workers > 1 && results.is_empty() && queue.len() - index >= 2 && design.can_fork() {
            let keys = &queue[index..queue.len().min(index + 64)];
            // Issue potentially expensive siblings first. run_ordered
            // returns results by index, so publication, type IDs and
            // diagnostics still follow the original discovery queue.
            let mut order = (0..keys.len()).collect::<Vec<_>>();
            order.sort_by_cached_key(|&i| {
                std::cmp::Reverse(
                    analyzed
                        .get(&keys[i].name)
                        .map(|module| module.parsed().module_workload(&module.name)),
                )
            });
            let Ok(batch) = celox_frontend_core::tasks::run_ordered::<_, std::convert::Infallible>(
                &order,
                workers,
                |n| {
                    let key = &keys[n];
                    let Some(base) = analyzed.get(&key.name) else {
                        return Ok(None);
                    };
                    if !key.defparams.is_empty()
                        || key
                            .parameter_overrides
                            .iter()
                            .any(|p| p.bound_type.is_some() || p.bound_pattern.is_some())
                    {
                        return Ok(None);
                    }
                    let mut found = Vec::new();
                    let result = design.independent(|context| {
                        analyze_specialization(
                            base,
                            context,
                            key,
                            sv::ast::ResolvedHierarchy::default(),
                            sv::ast::HierarchicalAccess::default(),
                            &mut found,
                        )
                        .ok()
                    });
                    Ok(result.map(|pending| (pending, found)))
                },
            )
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            results = batch.into();
        }
        let key = queue[index].clone();
        index += 1;
        let base = analyzed
            .get(&key.name)
            .ok_or_else(|| unsupported_sv_instance(key.name.clone()))?;
        let module_id = module_ids[&key];
        // Discovery needs only instance bindings and reflected declarations.
        // Executable lowering is deferred until hierarchy and foreign writers
        // are known, rather than constructing and discarding a full SimModule.
        let ready = results
            .pop_front()
            .flatten()
            .and_then(|(pending, found)| design.accept_independent(pending).map(|ir| (ir, found)));
        let discovery = if let Some((ir, found)) = ready {
            #[cfg(test)]
            super::tests::record_discovery(&key);
            warnings.extend(found);
            Ok(ir)
        } else {
            // Errors (including unresolved hierarchical names) and
            // analyses with shared state need the preceding modules.

            analyze_specialization(
                base,
                &mut design,
                &key,
                sv::ast::ResolvedHierarchy::default(),
                sv::ast::HierarchicalAccess::default(),
                warnings,
            )
        }
        .and_then(|ir| {
            let source = ir
                .modules()
                .iter()
                .find(|module| module.name() == base.name)
                .ok_or_else(|| sv::AnalyzerError::Unsupported(format!("module `{}`", base.name)))?;
            let declarations = hierarchy::ElaboratedModule::from_declarations(source, &key)?;
            Ok((declarations, ir))
        });
        let module = match discovery {
            Ok((declarations, ir)) => {
                // An unqualified reference to the enclosing module in a
                // nested program need not produce a dotted-name diagnostic.
                // Resolve those candidates after discovering the parents.
                if ir
                    .modules()
                    .iter()
                    .any(|m| m.name() == base.name && m.is_program())
                    && base
                        .parsed()
                        .hierarchical_names(&base.name, &base.packages)
                        .iter()
                        .any(|path| path.len() == 1)
                {
                    hierarchical_modules.push(module_id);
                } else {
                    discovery_analyses.insert(module_id, ir);
                }
                declarations
            }
            // Elaborate the hierarchy below the module before resolving its
            // hierarchical names.
            Err(error) if super::specialize::waits_for_hierarchy(&error) => {
                hierarchical_modules.push(module_id);
                specialize_module_declarations(base, &mut design, &key)?
            }
            Err(mut error) => {
                if let Some(path) = instance_paths.get(&key)
                    && !path.is_empty()
                {
                    error.bind_elaboration_instance_path(path);
                }
                return Err(error.into());
            }
        };
        let module = elaborated.entry(module_id).or_insert(module);
        let parent_path = instance_paths.get(&key).cloned().unwrap_or_default();
        for instance in module.instances() {
            let child_key = LoweredSvModuleKey::instance_key(instance);
            if !analyzed.contains_key(&child_key.name) {
                return Err(unsupported_sv_instance(child_key.name.clone()).into());
            }
            let child_path = child_instance_path(&parent_path, instance);
            instance_paths
                .entry(child_key.clone())
                .or_insert(child_path);
            if !module_ids.contains_key(&child_key) {
                register_specialization_parent(&child_key, &key, &mut specialization_parents)?;
                let child_id = ModuleId(module_ids.len());
                module_ids.insert(child_key.clone(), child_id);
                queue.push(child_key);
            }
        }
    }

    // The ids of interface instances depend on the elaborated hierarchy.
    // Analysis builds each virtual interface access once, with placeholders
    // for the instance it selects; repeat each for the instances now known.
    checkpoint!("discovery");
    // Reuse a specialization until a name in an active scope binds to
    // a different subroutine or constant through different parents.
    // Refining that branch changes the ids in the references and calls.
    let discovered = module_ids.len();
    let (keys, mut outward, mut references, mut analyses, mut foreign_references, local_calls) = 'bind: loop {
        let keys: HashMap<ModuleId, &LoweredSvModuleKey> =
            module_ids.iter().map(|(key, &id)| (id, key)).collect();
        let hierarchy = hierarchy::Hierarchy::new(
            root_id,
            hidden_root,
            &keys,
            &module_ids,
            &elaborated,
            &analyzed,
        );
        // The signals that hierarchical names write gain writers outside their
        // own modules. Collect them from the analyzed modules, independently of
        // the order the modules are lowered in.
        // The tasks and functions called through virtual interfaces whose
        // hierarchical names each instance finds from its parent (IEEE 1800-2023
        // 23.8) are built now, with the object of every instance, before the
        // analyses that call them.
        let mut outward = HashMap::default();
        for (key, names) in design.virtual_interface_outward() {
            let mut objects: Vec<(Vec<String>, sv::ast::Type, bool)> = Vec::new();
            let mut holders: Vec<_> = elaborated.keys().copied().collect();
            holders.sort_by_key(|module| module.0);
            for module_id in holders {
                for handle in elaborated[&module_id]
                    .interface_handles
                    .iter()
                    .filter(|handle| handle.interface == key && !handle.port)
                {
                    let scope = sv::InterfaceBodyScope {
                        handle: handle.handle.clone(),
                        blocks: handle.blocks.clone(),
                        interface: key.clone(),
                    };
                    let mut members = Vec::new();
                    for components in &names {
                        let object =
                        hierarchy::outward_object(&hierarchy, module_id, &scope, components)?
                            .ok_or_else(|| {
                                sv::AnalyzerError::Unsupported(format!(
                                    "hierarchical name `{}` of a task or function of interface instance `{}` called through a virtual interface, which names no object",
                                    components.join("."),
                                    handle.handle
                                ))
                            })?;
                        match objects.iter().find(|(known, ..)| known == components) {
                            Some((_, r#type, is_net))
                                if *r#type != object.r#type || *is_net != object.is_net =>
                            {
                                return Err(sv::AnalyzerError::Unsupported(format!(
                                "hierarchical name `{}` of a task or function of interface `{key}` called through a virtual interface, which denotes objects of different types in different instances",
                                components.join(".")
                            ))
                            .into());
                            }
                            Some(_) => {}
                            None => objects.push((
                                components.clone(),
                                object.r#type.clone(),
                                object.is_net,
                            )),
                        }
                        members.push((
                            sv::ast::virtual_interfaces::outward_member(components),
                            object,
                        ));
                    }
                    outward.insert((module_id, handle.handle.clone()), members);
                }
            }
            design.resolve_virtual_interface_outward(&analyzed[&top].packages, &key, &objects)?;
        }
        let mut references = HashMap::default();
        let mut analyses = HashMap::default();
        let mut foreign_references: HashMap<ModuleId, HashSet<String>> = HashMap::default();
        // A module that calls a subroutine of another instance through a
        // hierarchical name is analyzed after the callee, whose analyzed body it
        // imports (see `hierarchy::calls`).
        let mut local_calls = HashMap::default();
        let mut pending = hierarchical_modules.clone();
        while !pending.is_empty() {
            let mut deferred = Vec::new();
            for &module_id in &pending {
                let key = keys[&module_id];
                let (mut resolved, mut calls) = hierarchy::resolve(&hierarchy, module_id);
                let analysis = |id: &ModuleId| {
                    analyses
                        .get(id)
                        .or_else(|| discovery_analyses.get(id))
                        .and_then(|ir: &sv::Ir| {
                            ir.modules()
                                .iter()
                                .find(|module| module.name() == keys[id].name)
                        })
                };
                let mut interface_calls = Vec::new();
                let analyzed_ir = loop {
                    // The callees whose analyses are done. The scan of the
                    // module's names also finds calls in inactive generate
                    // branches: one whose callee is still to come waits only
                    // once the analysis needs it.
                    let mut callees = Vec::new();
                    let mut waiting = Vec::new();
                    let mut aliases = interface_calls.clone();
                    for call in &calls {
                        let (id, name) = call.callee()?;
                        // A call back to this instance needs no imported body.
                        // Resolve the alias against the local declarations in
                        // this analysis, including their DPI defaults (23.8).
                        if call.local {
                            aliases.push((call.written.clone(), name.to_owned()));
                            continue;
                        }
                        match analysis(&id) {
                            Some(module) => callees.push(hierarchy::calls::CallTarget {
                                call,
                                id,
                                module,
                                references: references.get(&id).map_or(&[][..], Vec::as_slice),
                            }),
                            None => waiting.push((call.written.as_str(), id)),
                        }
                    }
                    let signals: Vec<_> = resolved
                        .iter()
                        .map(|reference| reference.signal.clone())
                        .collect();
                    let mut subroutines = Vec::new();
                    let mut dpi_imports = Vec::new();
                    let mut bodies = Vec::new();
                    for callee in &callees {
                        let (_, name) = callee.call.callee()?;
                        if let Some(import) = callee
                            .module
                            .dpi_imports()
                            .iter()
                            .find(|item| item.name() == name)
                        {
                            dpi_imports.push(import.renamed(callee.call.written.clone()));
                        } else {
                            subroutines.push(callee.signature(&hierarchy, module_id)?);
                            bodies.push(callee);
                        }
                    }
                    match analyze_specialization(
                        &analyzed[&key.name],
                        &mut design,
                        key,
                        sv::ast::ResolvedHierarchy {
                            objects: sv::ast::HierarchicalObjects {
                                signals: &signals,
                                subroutines: &subroutines,
                                dpi_imports: &dpi_imports,
                            },
                            local_calls: &aliases,
                            forced: &[],
                        },
                        sv::ast::HierarchicalAccess::default()
                            .with_read_only(&hierarchy::read_only_names(&resolved, &elaborated)),
                        &mut Vec::new(),
                    ) {
                        Ok(mut ir) => {
                            let mut imported = hierarchy::calls::Imported::default();
                            if let Some(module) =
                                ir.modules().iter().find(|module| module.name() == key.name)
                            {
                                for callee in bodies {
                                    hierarchy::calls::import(
                                        &hierarchy,
                                        module,
                                        callee,
                                        &resolved,
                                        &mut imported,
                                    )?;
                                }
                            }
                            if let Some(module) = ir.module_mut(&key.name) {
                                module.import_subroutines(
                                    imported.subroutines,
                                    imported.signals,
                                    imported.locals,
                                    imported.dpi_imports,
                                );
                            }
                            resolved.extend(imported.references);
                            if !aliases.is_empty() {
                                local_calls.insert(module_id, aliases);
                            }
                            break Some(ir);
                        }
                        // A name with an instance index that is a constant
                        // expression reaches the analysis with the index
                        // evaluated.
                        Err(error) => match unresolved_name(&error) {
                            // A name of the body of an interface instance of the
                            // module, which the module's scopes are searched for.
                            Some((components, Some(scope)))
                                if hierarchy::resolve_interface_name(
                                    &hierarchy,
                                    module_id,
                                    scope,
                                    components,
                                    &mut resolved,
                                )? => {}
                            // Calls left unbound by an interface instance and
                            // its host follow the host's upward path (23.8).
                            Some((components, scope)) => {
                                let mut binding = None;
                                let mut qualified = None;
                                let mut local = None;
                                if let Some(scope) = scope
                                    && !scope.blocks.is_empty()
                                    && components.len() > 1
                                    && components[0] != "$root"
                                {
                                    binding = Some(sv::InterfaceBodyScope::call_key(
                                        &scope.handle,
                                        &components.join("."),
                                    ));
                                    match hierarchy::interface_call(
                                        &hierarchy, module_id, scope, components,
                                    )? {
                                        Some(hierarchy::InterfaceCall::Local(name)) => {
                                            local = Some(name)
                                        }
                                        Some(hierarchy::InterfaceCall::Sibling(path)) => {
                                            qualified = Some(path)
                                        }
                                        None => {}
                                    }
                                }
                                let written_len = components.len();
                                let components = qualified.as_deref().unwrap_or(components);
                                let path = components.join(".");
                                if waiting.iter().any(|(written, _)| *written == path) {
                                    if waiting
                                        .iter()
                                        .any(|&(written, id)| written == path && id == module_id)
                                    {
                                        return Err(sv::AnalyzerError::Unsupported(format!(
                                            "hierarchical call `{path}` of a subroutine of the \
                                         calling module itself"
                                        ))
                                        .into());
                                    }
                                    // The callee's own analysis is still to come.
                                    break None;
                                }
                                if let Some(key) = binding {
                                    let declared = local.is_some();
                                    let alias = (key, local.unwrap_or_else(|| path.clone()));
                                    if !interface_calls.contains(&alias) {
                                        interface_calls.push(alias);
                                        // A generated declaration or a previously imported
                                        // body is already available in the host.
                                        if declared || calls.iter().any(|call| call.written == path)
                                        {
                                            continue;
                                        }
                                    }
                                }
                                match hierarchy::bind(
                                    &hierarchy,
                                    module_id,
                                    components,
                                    components.len() - written_len,
                                    &mut resolved,
                                    &mut calls,
                                ) {
                                    Ok(true) => {}
                                    Ok(false) => return Err(error.into()),
                                    Err(hierarchy::ResolutionError::Invalid(reason)) => {
                                        return Err(reason.into());
                                    }
                                    Err(hierarchy::ResolutionError::Specialize {
                                        child,
                                        groups,
                                    }) => {
                                        let original = keys[&child].clone();
                                        hierarchy::split(
                                            child,
                                            original,
                                            groups,
                                            &mut module_ids,
                                            &mut elaborated,
                                            &mut hierarchical_modules,
                                            &mut discovery_analyses,
                                        );
                                        continue 'bind;
                                    }
                                }
                            }
                            _ => {
                                let mut error = error;
                                if let Some(path) = instance_paths.get(key)
                                    && !path.is_empty()
                                {
                                    error.bind_elaboration_instance_path(path);
                                }
                                return Err(error.into());
                            }
                        },
                    }
                };
                let Some(ir) = analyzed_ir else {
                    deferred.push(module_id);
                    continue;
                };
                for reference in &resolved {
                    for (target_module, target) in &reference.targets {
                        foreign_references
                            .entry(*target_module)
                            .or_default()
                            .insert(target.clone());
                    }
                }
                references.insert(module_id, resolved);
                analyses.insert(module_id, ir);
            }
            if deferred.len() == pending.len() {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "hierarchical calls between the subroutines of modules `{}`",
                    deferred
                        .iter()
                        .map(|id| keys[id].name.as_str())
                        .collect::<Vec<_>>()
                        .join("`, `")
                ))
                .into());
            }
            pending = deferred;
        }
        // Check every elaborated declaration, including unused imports. C
        // prototypes alone cannot distinguish [7:0] from [0:7] (35.5.4).
        let mut linkage = HashMap::default();
        for (module_id, ir) in analyses.iter().chain(&discovery_analyses) {
            let key = keys[module_id];
            let Some(module) = ir.modules().iter().find(|module| module.name() == key.name) else {
                continue;
            };
            for import in module.dpi_imports() {
                let owners = import
                    .prototype_enumerations()
                    .filter_map(|(_, name, scope)| scope.map(|scope| (name, scope)))
                    .map(|(name, scope)| {
                        hierarchy.dpi_enum_instance(*module_id, scope, import.c_name(), name)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let (previous, previous_owners) = match linkage.entry(import.c_name()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert((import, owners));
                        continue;
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                };
                if !import.same_prototype(previous) || owners != *previous_owners {
                    let describe = |decl: &sv::ir::DpiImport| {
                        let property = if decl.is_context() { "context " } else { "" };
                        let mut details = format!(
                            "packed bounds {:?}",
                            decl.packed_bounds().collect::<Vec<_>>()
                        );
                        for (position, name, scope) in decl.prototype_enumerations() {
                            use std::fmt::Write;
                            if position == 0 {
                                details.push_str(", result");
                            } else {
                                write!(details, ", argument {position}").unwrap();
                            }
                            details.push_str(" enum ");
                            if let Some(scope) = scope {
                                write!(details, "{scope}::").unwrap();
                            }
                            details.push_str(name);
                        }
                        format!("{property}{} ({details})", procedural::dpi_function(decl))
                    };
                    return Err(ParserError::ExternSignatureMismatch {
                        name: import.c_name().into(),
                        first: describe(previous),
                        second: describe(import),
                    }
                    .into());
                }
            }
        }
        break (
            keys,
            outward,
            references,
            analyses,
            foreign_references,
            local_calls,
        );
    };
    let mut foreign_writes: HashMap<ModuleId, HashMap<String, hierarchy::ForeignWrites>> =
        HashMap::default();
    // The variables and nets that `force` statements force through
    // hierarchical names (IEEE 1800-2023 10.6.2), by specialization: the
    // forcing module's companion controls denote their controls, which
    // their own module declares, and whose writes of them depend on. Every
    // instance of a forced specialization carries the controls, each with
    // its own storage; an instance no force names never sets them.
    let mut forced: HashMap<ModuleId, Vec<String>> = HashMap::default();
    for (module_id, ir) in &analyses {
        let key = keys[module_id];
        let Some(module) = ir.modules().iter().find(|module| module.name() == key.name) else {
            continue;
        };
        for signal in module.signals() {
            let Some(control) = signal.force_control() else {
                continue;
            };
            if signal.hierarchical().is_none() || control.role != sv::ir::ForceRole::Enable {
                continue;
            }
            let Some(reference) = references[module_id].iter().find(
                |reference: &&hierarchy::HierarchicalReference| {
                    reference.signal.name == control.target
                },
            ) else {
                continue;
            };
            for (target_module, target) in &reference.targets {
                let names = forced.entry(*target_module).or_default();
                if !names.contains(target) {
                    names.push(target.clone());
                }
            }
        }
    }
    // A forced specialization is analyzed again with its forced names, also
    // when its own hierarchical names were analyzed above.
    let mut forced_discovery = HashMap::default();
    for (&module_id, names) in &mut forced {
        names.sort();
        if let Some(ir) = discovery_analyses.remove(&module_id) {
            forced_discovery.insert(module_id, ir);
        }
        if analyses.remove(&module_id).is_none() && interpretation == Interpretation::Disabled {
            continue;
        }
        let key = keys[&module_id];
        let signals: Vec<_> = references
            .entry(module_id)
            .or_default()
            .iter()
            .map(|reference| reference.signal.clone())
            .collect();
        let ir = analyze_specialization(
            &analyzed[&key.name],
            &mut design,
            key,
            sv::ast::ResolvedHierarchy {
                objects: sv::ast::HierarchicalObjects {
                    signals: &signals,
                    ..Default::default()
                },
                local_calls: local_calls.get(&module_id).map_or(&[], Vec::as_slice),
                forced: names,
            },
            sv::ast::HierarchicalAccess::default().with_read_only(&hierarchy::read_only_names(
                &references[&module_id],
                &elaborated,
            )),
            &mut Vec::new(),
        )
        .map_err(|mut error| {
            if let Some(path) = instance_paths.get(key)
                && !path.is_empty()
            {
                error.bind_elaboration_instance_path(path);
            }
            error
        })?;
        analyses.insert(module_id, ir);
    }
    // The elaboration served to resolve the hierarchical names, and below
    // to number the instances.

    // The ids of interface instances depend on the elaborated hierarchy.
    // Analysis builds each virtual interface access once, with placeholders
    // for the instance it selects; repeat each for the instances now known.
    // The overrides of module classes, of every analysis, join the
    // dispatchers of every module; they are repeated for the instances of
    // their modules, as virtual interface accesses are.
    let overrides = exported_overrides(discovery_analyses.values().chain(analyses.values()))?;
    // A module that hierarchical names reach declared its instances by its
    // declarations alone, before the analysis that exports its overrides.
    for (&module_id, ir) in &analyses {
        let Some(module) = ir
            .modules()
            .iter()
            .find(|module| module.name() == keys[&module_id].name)
        else {
            continue;
        };
        if let Some(elaborated) = elaborated.get_mut(&module_id) {
            for handle in module.interface_handles() {
                if handle.handle != sv::ir::MODULE_HANDLE {
                    continue;
                }
                // Keep hierarchical aliases rooted at the declaring instance
                // when a method (including a DPI export) is dispatched elsewhere.
                for (member, _) in &handle.members {
                    if let Some(reference) = references[&module_id].iter().find(|reference| {
                        !reference.signal.local
                            && reference.signal.name == *member
                            && !reference.targets.is_empty()
                    }) {
                        outward
                            .entry((module_id, handle.handle.clone()))
                            .or_default()
                            .push((
                                member.clone(),
                                hierarchy::OutwardObject::from_reference(reference),
                            ));
                    }
                }
                if !elaborated
                    .interface_handles
                    .iter()
                    .any(|known| known.handle == handle.handle)
                {
                    elaborated.interface_handles.push(handle.clone());
                }
            }
        }
    }
    let mut modules: HashMap<String, Vec<sv::ast::virtual_interfaces::VirtualInterfaceMember>> =
        HashMap::default();
    for export in &overrides {
        for module in export.modules() {
            modules.entry(module.to_owned()).or_default();
        }
        for (module, member) in &export.members {
            let known = modules.entry(module.clone()).or_default();
            if !known.iter().any(|known| known.name == member.name) {
                known.push(member.clone());
            }
        }
    }
    // The virtual interfaces of the design, with every specialization of a
    // parameterized interface that the analyses above named (25.9).
    let virtual_interfaces = design.virtual_interfaces().cloned();
    let definitions = virtual_interfaces::Definitions {
        interfaces: virtual_interfaces.as_deref(),
        modules,
        outward,
    };
    let virtual_instances = (definitions.interfaces.is_some() || !definitions.modules.is_empty())
        .then(|| {
            virtual_interfaces::Instances::elaborate(
                root_id,
                &module_ids,
                &elaborated,
                &definitions,
            )
        });
    let port_homes = virtual_interfaces::port_homes(root_id, &module_ids, &elaborated);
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
    if virtual_instances.is_some() || !overrides.is_empty() {
        let names: HashMap<ModuleId, &str> = module_ids
            .iter()
            .map(|(key, &id)| (id, key.name.as_str()))
            .collect();
        for (module_id, ir) in &mut discovery_analyses {
            ir.expand_instances(&expansion);
            if let Some(source) = ir
                .modules()
                .iter()
                .find(|module| Some(module.name()) == names.get(module_id).copied())
            {
                virtual_sources.insert(*module_id, source.clone());
            }
        }
    }
    for (module_id, ir) in &mut analyses {
        ir.expand_instances(&expansion);
        let key = keys[module_id];
        if let Some(module) = ir.modules().iter().find(|module| module.name() == key.name) {
            hierarchy::collect_foreign_writes(module, &references[module_id], &mut foreign_writes);
        }
    }
    // Signals that denote members of interface instances for virtual
    // interfaces, which other modules then write and watch.
    let mut virtual_references: HashMap<ModuleId, Vec<hierarchy::HierarchicalReference>> =
        HashMap::default();
    if let Some(instances) = &virtual_instances {
        for (&module_id, ir) in
            virtual_sources
                .iter()
                .chain(analyses.iter().filter_map(|(module_id, ir)| {
                    let key = keys[module_id];
                    Some((
                        module_id,
                        ir.modules()
                            .iter()
                            .find(|module| module.name() == key.name)?,
                    ))
                }))
        {
            let references = instances.references(ir, &definitions, &mut design);
            if references.is_empty() {
                continue;
            }
            hierarchy::collect_virtual_writes(ir, &references, &mut foreign_writes);
            virtual_references.insert(module_id, references);
        }
    }
    drop(virtual_sources);
    let analyze_refs =
        |design: &sv::Design, writes: &mut HashMap<_, _>, referenced: &mut HashMap<_, _>| {
            ref_ports::analyze(
                root_id,
                &keys,
                &module_ids,
                &elaborated,
                &analyses,
                &discovery_analyses,
                &forced_discovery,
                &references,
                &virtual_references,
                design,
                &forced,
                writes,
                referenced,
            )
        };
    // Every instance of a forced specialization carries its force
    // controls; report the specializations that more than one instance
    // shares, once.
    if !forced.is_empty() {
        let mut counts: HashMap<ModuleId, usize> = HashMap::default();
        // A path deeper than the number of specializations goes round
        // a cycle of instances, which the validation of the module
        // graph below reports; nothing is counted then.
        let mut pending = vec![(root_id, 1usize, 0usize)];
        while let Some((module_id, count, depth)) = pending.pop() {
            if depth > elaborated.len() {
                counts.clear();
                break;
            }
            *counts.entry(module_id).or_default() += count;
            for instance in elaborated[&module_id].instances() {
                if let Some(&child) = module_ids.get(&LoweredSvModuleKey::instance_key(instance)) {
                    pending.push((child, count, depth + 1));
                }
            }
        }
        let mut forced_modules: Vec<_> = forced
            .iter()
            .map(|(module_id, names)| (keys[module_id].name.clone(), module_id, names))
            .collect();
        forced_modules.sort_by(|left, right| left.0.cmp(&right.0));
        for (module, module_id, names) in forced_modules {
            let instances = counts.get(module_id).copied().unwrap_or(0);
            if instances > 1 {
                warnings.push((
                    crate::FrontendWarningKind::ForcedSpecialization {
                        module,
                        forced: names
                            .iter()
                            .map(|name| format!("`{name}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                        instances,
                    },
                    None,
                ));
            }
        }
    }
    // A writer reached through a ref port can affect how an edge is
    // scheduled. Resolve those writes before either plan selects its edges.
    let ref_ports::RefPortAnalysis {
        targets: ref_port_targets,
        same_instance_aliased,
        same_instance_alias_groups,
        same_instance_alias_partitions,
    } = analyze_refs(&design, &mut foreign_writes, &mut foreign_references)?;
    let event_inputs = event_inputs::Inputs::bind(
        &module_ids,
        &elaborated,
        |id| ref_ports::ir_module(id, &keys, &analyses, &discovery_analyses, &forced_discovery),
        references.iter().chain(&virtual_references),
        &analyzed[&top].packages,
        &mut design,
    )?;
    // Once every specialization is present, both tiers can use these
    // exact bodies, including during a level-list retry. Keep the resolved
    // modules for the retry instead of retaining their class libraries
    // and analyzing the same source again.
    let direct = interpretation != Interpretation::Disabled && force_signals.is_empty();
    let resolved = module_ids
        .values()
        .all(|id| analyses.contains_key(id) || discovery_analyses.contains_key(id));
    if resolved && direct {
        let packages = std::sync::Arc::new(analyzed[&top].packages.finish_analysis(&mut design));
        for module in analyzed.values_mut() {
            module.source = None;
            module.packages = packages.clone();
        }
    }
    emit_hierarchy_elaboration_warnings(
        root_id,
        &root_instance_path,
        &keys,
        &module_ids,
        &elaborated,
        &analyses,
        &discovery_analyses,
        &mut HashSet::default(),
        warnings,
    );
    // Virtual member references and module-class dispatch use the same
    // concrete instance numbers on both execution paths.
    let mut hierarchy = None;
    let mut binding_failure = None;
    let mut identities = (tier.is_some() && interpretation == Interpretation::Timed)
        .then(staging::Identities::default);
    if direct
        && let base = &analyzed[&top]
        && let Some(mut plan) = (direct_hierarchy::Hierarchy {
            modules: &analyzed,
            ids: &module_ids,
            instances: &elaborated,
            analyses: &discovery_analyses,
            resolved: &analyses,
            references: &references,
            virtual_references: &virtual_references,
            foreign_writes: &foreign_writes,
            event_inputs: &event_inputs,
            alias_partitions: &same_instance_alias_partitions,
            virtual_instances: virtual_instances.as_ref(),
            site_homes: &site_homes,
            four_state,
            temporaries: analysis_options.shared_always_temporaries,
            foreign_references: &foreign_references,
            mode: interpretation,
            allow_inferred_latches,
        })
        .lower(
            &root_key,
            &base.packages,
            &mut design,
            warnings,
            &mut binding_failure,
            &mut identities,
        )?
    {
        // Discovery can stop at an unresolved hierarchical reference.
        // Emit diagnostics from the completed analyses too, as scheduled
        // specialization does. The source collector deduplicates by site.
        for ir in analyses.values() {
            warnings.extend(crate::warning::analyzer_warnings(ir.warnings()));
        }
        if !plan.forces.is_empty() {
            // Direct binding has resolved every reachable specialization.
            let source = |id: ModuleId| {
                let key = keys.get(&id)?;
                analyses
                    .get(&id)
                    .or_else(|| discovery_analyses.get(&id))?
                    .modules()
                    .iter()
                    .find(|m| m.name() == key.name)
            };
            validate_forced_inputs(source(root_id).expect("the bound top was analyzed"))?;
            validate_forced_interface_members(
                &module_ids,
                |id| Some((source(id)?, elaborated.get(&id)?.instances())),
                &forced,
            )?;
        }
        plan.hidden_root = hidden_root;
        if hidden_root {
            for site in &mut plan.sites {
                if let Some(scope) = &mut site.scope
                    && let Some(path) = scope.strip_prefix(&format!("{top}."))
                {
                    *scope = path.to_owned();
                }
            }
        }
        plan.precision =
            celox_design::TimePrecision::try_from(base.packages.global_time_precision())
                .map_err(|e| sv::AnalyzerError::Unsupported(e.to_string()))?;
        let (Some(compiler), Some(ids)) = (tier.as_deref_mut(), identities.as_mut()) else {
            return Ok(Some(Lowered::Direct(Box::new(plan))));
        };
        hierarchy = Some(ids.hierarchy(&plan)?);
        let procedures = std::mem::take(&mut ids.procedures);
        let mut diagnostics = Vec::new();
        crate::warning::append_unique_warnings(sources, &mut diagnostics, warnings.clone());
        *published = true;
        if !compiler.start(Box::new(plan), procedures, diagnostics) {
            return Ok(None);
        }
        // Only a successfully published plan can enter native scheduling.
        // No second analysis, and no second execution of initial statements.
        interpretation = Interpretation::Disabled;
    } else {
        // Unpublished partial plans have no continuation.
        identities = None;
    }
    // A failed direct binding still needs the port and driver diagnostics.
    // In containers, discovering the CPU quota can require walking cgroups.
    let parallel = &options.unwrap_or_else(parallel);
    drop(forced_discovery);
    // Scheduled lowering reconstructs the instances from the same
    // source IR. Retain the targets selected during call resolution.
    let mut call_routes: HashMap<ModuleId, Vec<(usize, ModuleId)>> = HashMap::default();
    if module_ids.len() != discovered {
        for (&parent, module) in &elaborated {
            for (index, instance) in module.instances().iter().enumerate() {
                if let Some(target) = instance.upward_variant {
                    call_routes.entry(parent).or_default().push((index, target));
                }
            }
        }
    }
    // A scheduled specialization can need a new analysis after the
    // elaborated modules have been released.
    let read_only: HashMap<_, _> = references
        .iter()
        .filter_map(|(&id, refs)| {
            let names = hierarchy::read_only_names(refs, &elaborated);
            (!names.is_empty()).then_some((id, names))
        })
        .collect();
    drop(elaborated);
    checkpoint!("hierarchy");

    if resolved && direct {
        // Both the initial schedule and any revised one use the same
        // resolved IDs. A hierarchical analysis supersedes discovery.
        for (id, ir) in discovery_analyses.drain() {
            analyses.entry(id).or_insert(ir);
        }
    }

    // A store of a class property that a level wait reads, in any module,
    // wakes the wait (see `ff::property_changes`).
    let mut properties = BTreeSet::new();
    // Every module shares the format of `%t` if any calls `$timeformat`.
    let mut time_format = false;
    for module_id in module_ids.values() {
        let key = keys[module_id];
        let ir = analyses
            .get(module_id)
            .or_else(|| discovery_analyses.get(module_id));
        if let Some(module) = ir
            .into_iter()
            .flat_map(|ir| ir.modules())
            .find(|module| module.name() == key.name)
        {
            ff::watched_properties(module, &mut properties);
            time_format |= ff::calls_time_format(module);
        }
    }
    package_watched_properties(&analyzed[&top].packages, &design, &mut properties);
    time_format |= packages_call_time_format(&analyzed[&top].packages, &design);

    // Level-sensitive always blocks in a static combinational loop may
    // converge as event processes. Demote the participating blocks and retry;
    // the runtime then evaluates convergence using their authored sensitivity.
    // Whether any module or package of the design can construct a
    // covergroup: read from the analyses, whose subroutine lists hold a
    // constructor wherever one can be called (see
    // `sv::ir::Module::constructs_covergroup`).
    let no_covergroups = !constructs_covergroups(
        discovery_analyses.values().chain(analyses.values()),
        &analyzed[&top].packages,
        &design,
    );
    // Aliases can cross module and package boundaries. Only the
    // complete design can rule out updates through a reference cell.
    let no_element_references = !discovery_analyses
        .values()
        .chain(analyses.values())
        .flat_map(|ir| ir.modules())
        .chain(
            analyzed[&top]
                .packages
                .specialized_state_modules_unordered(&design),
        )
        .any(ff::containers::binds_element);
    // The demoted level lists by specialization key, which a retry keeps:
    // an interconnect specialization's clone, made anew in every attempt,
    // keeps its key (see `level_list_demotions`).
    let mut demoted: HashMap<LoweredSvModuleKey, HashSet<usize>> = HashMap::default();
    let mut trace = trace;
    let no_foreign_writes = HashMap::default();
    // Specialization keys, resolved hierarchical names and foreign writers are
    // fixed above. Each attempt lowers every module: elaboration takes the
    // lowered modules, and scheduling, the frontend's largest step, runs
    // without them. A retry lowers them all again from their analyses, with
    // the interconnects resolved anew from the specializations as they were
    // before the first attempt.
    let initial_module_ids = module_ids.clone();
    let mut lowered_modules = HashMap::default();
    let no_foreign_references = HashSet::default();
    loop {
        // Each specialization still to lower is prepared in the order of
        // `module_ids`, which may analyze it, and then lowered on its own,
        // on up to `compile_workers` threads, the largest first. What they
        // give is passed on in that order, up to the first that fails, as
        // lowering them one after another would.
        //
        // A clone of an interconnect specialization with level lists of its
        // own demoted is lowered with them after the specializations, from
        // the analysis of the module it is cloned from, for the resolution
        // of the interconnects to take instead of a copy (see
        // `resolve_interconnects`).
        let mut pending: Vec<(&LoweredSvModuleKey, ModuleId)> = module_ids
            .iter()
            .filter(|(_, module_id)| !lowered_modules.contains_key(*module_id))
            .map(|(key, &module_id)| (key, module_id))
            .collect();
        let first_clone = pending.len();
        let mut clones: Vec<(&LoweredSvModuleKey, ModuleId)> = demoted
            .keys()
            .filter(|key| !key.interconnect_descriptor.is_empty())
            .filter_map(|key| Some((key, *module_ids.get(&cloned_from(key))?)))
            .collect();
        clones.sort_by_key(|(key, _)| key.interconnect_descriptor.clone());
        pending.extend(clones);
        let level_lists: Vec<HashSet<usize>> = pending
            .iter()
            .map(|(key, _)| level_list_demotions(&demoted, key))
            .collect();
        // The signals of other instances each one's names denote.
        let signals: Vec<Vec<_>> = pending
            .iter()
            .map(|(_, module_id)| {
                references
                    .get(module_id)
                    .into_iter()
                    .flatten()
                    .map(|reference: &hierarchy::HierarchicalReference| reference.signal.clone())
                    .collect()
            })
            .collect();
        let mut prepared = Vec::with_capacity(pending.len());
        let mut failure = None;
        for ((&(key, module_id), signals), level_lists) in
            pending.iter().zip(&signals).zip(&level_lists)
        {
            let mut prepare = || -> Result<_, FrontendError> {
                let base = analyzed
                    .get(&key.name)
                    .ok_or_else(|| unsupported_sv_instance(key.name.clone()))?;
                // An ordinary always procedure may share variables with
                // other procedures (6.5). Turning it into a combinational
                // definition is an execution optimization.
                let level_lists = if execution.is_some() {
                    LevelLists::Lowered {
                        demoted: level_lists,
                    }
                } else {
                    LevelLists::Processes
                };
                // Move out the discovery result: final lowering owns its source
                // module, so keeping another complete IR through retries is needless.
                let discovery_analysis = discovery_analyses.remove(&module_id);
                let mut warnings = Vec::new();
                let specialization = prepare_specialization(
                    base,
                    &mut design,
                    key,
                    four_state,
                    parallel.enabled(),
                    &mut warnings,
                    level_lists,
                    HierarchicalNames {
                        signals,
                        foreign_writes: foreign_writes
                            .get(&module_id)
                            .unwrap_or(&no_foreign_writes),
                        forced: forced.get(&module_id).map_or(&[], Vec::as_slice),
                        access: sv::ast::HierarchicalAccess::default()
                            .with_read_only(read_only.get(&module_id).map_or(&[], Vec::as_slice)),
                        analyzed: analyses.get(&module_id),
                        recursion_report: analysis_options.recursion_report.as_deref(),
                        force_out_of_line: analysis_options.force_out_of_line_calls,
                        home: module_id == root_id && !hidden_root,
                        next_state: NextStateOptions {
                            report: analysis_options.ff_next_state_report.as_deref(),
                            forms: analysis_options.ff_next_state,
                        },
                        properties: &properties,
                        time_format,
                        instances: Instances::Known(&expansion),
                        shared: SharedAlways {
                            continuation: identities
                                .as_ref()
                                .map(|ids| ids.published(module_id))
                                .transpose()?,
                            temporaries: analysis_options.shared_always_temporaries,
                            foreign_references: foreign_references
                                .get(&module_id)
                                .unwrap_or(&no_foreign_references),
                            no_covergroups,
                            no_element_references,
                            event_inputs: event_inputs.module(module_id),
                        },
                        same_instance_aliased: same_instance_aliased
                            .get(&module_id)
                            .unwrap_or(&no_foreign_references),
                        same_instance_alias_groups: same_instance_alias_groups
                            .get(&module_id)
                            .map_or(&[], Vec::as_slice),
                    },
                    discovery_analysis,
                );
                Ok((warnings, specialization))
            };
            match prepare() {
                Ok((warnings, Ok(specialization))) => prepared.push((warnings, specialization)),
                Ok((warnings, Err(error))) => {
                    failure = Some((warnings, FrontendError::from(error)));
                    break;
                }
                Err(error) => {
                    failure = Some((Vec::new(), error));
                    break;
                }
            }
        }
        let mut order = (0..prepared.len()).collect::<Vec<_>>();
        order.sort_by_key(|&index| std::cmp::Reverse(prepared[index].1.size()));
        let lowerings = celox_frontend_core::tasks::run_owned::<_, _, std::convert::Infallible>(
            prepared,
            &order,
            parallel.compile_workers,
            |_, (mut warnings, specialization)| {
                let mut report = None;
                let lowered = lower_specialization(specialization, &mut warnings, &mut report);
                Ok((warnings, report, lowered))
            },
        )
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let Ok(lowerings) = lowerings;
        let mut clone_lowerings = HashMap::default();
        for (index, ((key, module_id), (lowering_warnings, report, lowered))) in
            pending.iter().zip(lowerings).enumerate()
        {
            warnings.extend(lowering_warnings);
            if let (Some(lines), Some(path)) =
                (&report, analysis_options.recursion_report.as_deref())
            {
                recursion::append_lines(lines, path);
            }
            let mut lowered = lowered?;
            if let Some(routes) = call_routes.get(module_id) {
                for &(index, id) in routes {
                    lowered.instances[index].upward_variant = Some(id);
                }
            }
            if index < first_clone {
                lowered_modules.insert(*module_id, lowered);
            } else {
                clone_lowerings.insert((*key).clone(), lowered);
            }
        }
        if let Some((failure_warnings, error)) = failure {
            warnings.extend(failure_warnings);
            return Err(error);
        }
        checkpoint!("specialize_modules");
        resolve_inout_drivers(&module_ids, &mut lowered_modules);
        resolve_interconnects(&mut module_ids, &mut lowered_modules, clone_lowerings)?;
        let port_drivers = validate_specialized_instance_net_drivers(
            &module_ids,
            &lowered_modules,
            four_state,
            true,
        )?;
        strength_format::ports::propagate(
            &module_ids,
            &mut lowered_modules,
            references.iter().chain(&virtual_references),
            &port_drivers.shared,
        )?;
        validate_forced_interface_members(
            &module_ids,
            |id| {
                let module = lowered_modules.get(&id)?;
                Some((&module.source, &module.instances))
            },
            &forced,
        )?;
        let root = &lowered_modules[&root_id];
        if let Some(port) = root
            .port_order
            .iter()
            .map(|port_id| &root.variables[port_id])
            .find(|port| port.kind == VariableKind::Inout)
        {
            return Err(unsupported_sv_inout(port.path.join(".")).into());
        }
        validate_forced_inputs(&root.source)?;
        validate_sv_module_graph(
            &root_key,
            &module_ids,
            &lowered_modules,
            &mut HashSet::default(),
            &mut HashSet::default(),
        )?;

        // Waits and flip-flop domains of other modules may watch the
        // signals that hierarchical names reach.
        checkpoint!("validate_graph");
        let mut hierarchical_targets: HashMap<ModuleId, HashSet<String>> = HashMap::default();
        for reference in references
            .values()
            .flatten()
            .chain(virtual_references.values().flatten())
        {
            for (module, target) in &reference.targets {
                hierarchical_targets
                    .entry(*module)
                    .or_default()
                    .insert(target.clone());
            }
        }
        for (module, targets) in &ref_port_targets {
            hierarchical_targets
                .entry(*module)
                .or_default()
                .extend(targets.iter().cloned());
        }
        let no_targets = HashSet::default();
        let mut instance_values = Vec::new();
        let mut modules = HashMap::default();
        let mut module_names = HashMap::default();
        // A combinational loop through level lists is scheduled again with
        // them demoted, which lowers and elaborates every module anew; what
        // the demotion reads of the lowered modules is kept apart for it.
        // Without a list left to demote, a loop is final and the analyses
        // are released too.
        let candidates = LevelListCandidates::of(&lowered_modules, &module_ids, &demoted);
        let last_attempt = candidates.is_empty();
        let design_waits = DesignWaits::of(&lowered_modules);
        let mut home = None;
        let mut assignment_origins = HashMap::default();
        let mut guards = HashMap::default();
        let mut bodies = HashMap::default();
        for (key, &module_id) in &module_ids {
            // The elaborated modules take the lowered modules' symbolic
            // modules and calls instead of copies.
            let (mut sim_module, mut calls) = {
                let lowered = lowered_modules.get_mut(&module_id).unwrap();
                (
                    std::mem::take(&mut lowered.sim_module),
                    lowered.calls.take(),
                )
            };
            let lowered = &lowered_modules[&module_id];
            if let Some(references) = references.get(&module_id) {
                sim_module.hierarchical_bindings =
                    hierarchy::bindings(references, lowered, &lowered_modules)?;
            }
            if let Some(references) = virtual_references.get(&module_id) {
                sim_module.hierarchical_bindings.extend(hierarchy::bindings(
                    references,
                    lowered,
                    &lowered_modules,
                )?);
            }
            if let Some(instances) = &virtual_instances {
                instance_values.extend(instances.values(module_id, lowered));
            }
            let elaborated = elaborate_instances(
                &mut sim_module,
                lowered,
                key,
                &module_ids,
                &lowered_modules,
                &design_waits,
                &port_drivers,
                four_state,
                allow_inferred_latches,
                false,
                matches!(
                    parallel.unobserved_nets,
                    celox_design::DeadStorePolicy::PreserveTopPorts
                        | celox_design::DeadStorePolicy::PreserveAllPorts
                ),
                hierarchical_targets.get(&module_id).unwrap_or(&no_targets),
                same_instance_aliased.get(&module_id).unwrap_or(&no_targets),
                same_instance_alias_groups
                    .get(&module_id)
                    .map_or(&[][..], Vec::as_slice),
                same_instance_alias_partitions
                    .get(&module_id)
                    .map_or(&[][..], Vec::as_slice),
                warnings,
                calls.as_mut(),
                published.then(|| guards.entry(module_id).or_default()),
                &mut design,
            );
            if let (Some(graph), Some(path)) =
                (&calls, analysis_options.recursion_report.as_deref())
            {
                recursion::append(&lowered.source, graph, path);
            }
            assignment_origins.insert(module_id, elaborated?);
            // Port expressions and processes share the module's call graph.
            if let Some(functions) = calls.as_mut().and_then(|graph| graph.out_of_line.as_mut()) {
                if *published && !functions.bodies.is_empty() {
                    bodies.insert(module_id, staging::bodies(functions));
                }
                let kept = out_of_line::attach_functions(&mut sim_module, functions);
                // The state modules of the packages may call the root's
                // functions instead of lowering their own.
                if module_id == root_id && !hidden_root {
                    home = out_of_line::Home::new(
                        module_id,
                        &key.name,
                        lowered,
                        &sim_module,
                        functions,
                        &kept,
                    )
                    .map(std::sync::Arc::new);
                }
            }
            if let Some(authored) = analyzed[&key.name]
                .packages
                .configured_module_name(&key.name)
            {
                sim_module.name = authored.to_string();
            }
            module_names.insert(module_id, sim_module.name.clone());
            modules.insert(module_id, sim_module);
        }

        strength_format::ports::complete(
            root_id,
            &mut modules,
            &lowered_modules,
            four_state,
            &port_drivers.shared,
        )?;
        hierarchical_net_drivers::resolve(
            root_id,
            &mut modules,
            &lowered_modules,
            &assignment_origins,
            &port_drivers.shared,
            four_state,
            warnings,
        )?;
        strength_format::ports::shared::resolve(
            root_id,
            &mut modules,
            &lowered_modules,
            four_state,
            &port_drivers.shared,
            &port_drivers.switches,
        )?;
        checkpoint!("elaborate_instances");
        if interpretation == Interpretation::Rtl {
            // Report the first reachable timed process in instance order.
            let mut pending = vec![(root_id, top.to_string())];
            let mut seen = HashSet::default();
            while let Some((id, scope)) = pending.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(process) = modules[&id]
                    .processes
                    .iter()
                    .find(|p| p.slots.kind != celox_design::ProcessKind::Callable)
                {
                    let mut origin = process.origin.clone();
                    origin.scope = Some(scope);
                    return Err(ParserError::ProcessRequiresSimulation(origin).into());
                }
                for instance in lowered_modules[&id].instances.iter().rev() {
                    if let Some(&child) =
                        module_ids.get(&LoweredSvModuleKey::instance_key(instance))
                    {
                        pending.push((child, format!("{}.{}", scope, instance.instance_name)));
                    }
                }
            }
        }
        // Stop after validating the connections. A direct build must never
        // schedule symbolic RTL, even if no direct plan could be bound.
        if interpretation != Interpretation::Disabled {
            let detail = binding_failure.unwrap_or_else(|| {
                if !forced.is_empty() || !force_signals.is_empty() {
                    format!("hierarchical force targets in `{top}`")
                } else {
                    format!("unresolved hierarchy, package or event references in `{top}`")
                }
            });
            return Err(sv::AnalyzerError::Unsupported(detail).into());
        }
        for (key, id) in &module_ids {
            restore_interface_member_paths(modules.get_mut(id).unwrap(), &analyzed[&key.name]);
        }
        let package_states = package_states(
            &analyzed[&top].packages,
            &design,
            &properties,
            time_format,
            &expansion,
        );
        // Nothing reads the analyses past this point unless a retry lowers
        // modules again: release them before the packages are lowered.
        if last_attempt {
            drop(std::mem::take(&mut analyses));
            drop(std::mem::take(&mut discovery_analyses));
            drop(std::mem::take(&mut design));
            drop(std::mem::take(&mut analyzed));
        }
        let mut package_states = lower_package_states(
            package_states,
            parallel.compile_workers,
            module_ids.len(),
            four_state,
            parallel.enabled(),
            warnings,
            analysis_options.force_out_of_line_calls,
            analysis_options.recursion_report.as_deref(),
            home,
            identities.as_ref(),
            Some(&event_inputs),
        )?;
        validate_package_variable_drivers([&root_key], &module_ids, &lowered_modules)?;
        let mut packages = Vec::new();
        for (name, module_id, lowered) in &mut package_states {
            if let Some(functions) = lowered.calls.take().and_then(|graph| graph.out_of_line)
                && !functions.bodies.is_empty()
            {
                bodies.insert(*module_id, staging::bodies(&functions));
            }
            module_names.insert(*module_id, name.clone());
            modules.insert(*module_id, std::mem::take(&mut lowered.sim_module));
            packages.push((name.clone(), *module_id));
        }
        bind_package_variables(
            &mut modules,
            lowered_modules
                .iter()
                .map(|(&module_id, lowered)| (module_id, lowered)),
            &package_states,
        )?;
        let mut string_fields = HashMap::default();
        for (module_id, module) in lowered_modules
            .iter()
            .map(|(&id, module)| (id, module))
            .chain(package_states.iter().map(|(_, id, module)| (*id, module)))
        {
            for (&id, variable) in &module.variables {
                if let Some(bits) = &variable.embedded_strings {
                    string_fields
                        .entry(module_id)
                        .or_insert_with(Vec::new)
                        .push((id, bits.clone()));
                }
            }
        }
        let dump_ports = modules.values().any(|m| {
            m.host_request_sites.iter().any(|s| {
                s.kind == celox_design::HostRequestKind::Vcd
                    && s.operation == sv::ir::VcdTask::Ports as u32
            })
        });
        let ports: HashMap<_, _> = if dump_ports {
            lowered_modules
                .iter()
                .map(|(&id, module)| {
                    (
                        id,
                        evcd_ports(
                            &module.source,
                            &module.constants,
                            &module.parameter_types,
                            &module.variables,
                            &module.port_order,
                        ),
                    )
                })
                .collect()
        } else {
            HashMap::default()
        };
        let kernels: HashMap<_, _> = if *published {
            lowered_modules
                .iter_mut()
                .map(|(&id, module)| (id, module))
                .chain(
                    package_states
                        .iter_mut()
                        .map(|(_, id, module)| (*id, module)),
                )
                .map(|(id, module)| {
                    (
                        id,
                        staging::ScheduledModule::take(
                            module,
                            guards.remove(&id).unwrap_or_default(),
                            bodies.remove(&id).unwrap_or_default(),
                        ),
                    )
                })
                .collect()
        } else {
            HashMap::default()
        };
        attach_variable_sources(sources, &lowered_modules, &mut modules);
        let symbolic = SymbolicRtl {
            modules,
            module_names,
            root_id,
            hidden_root,
            packages,
            instance_values,
            site_homes: site_homes.clone(),
        };
        checkpoint!("packages");
        drop(package_states);
        drop(std::mem::take(&mut lowered_modules));
        if execution.is_none() {
            celox_frontend_core::symbolic::assembly::check_symbolic_rtl(
                symbolic,
                four_state,
                parallel,
                trace_options,
                trace,
            )?;
            return Ok(None);
        }
        let mut loop_members = Vec::new();
        let scheduled = celox_frontend_core::symbolic::assembly::schedule_with_hierarchy(
            symbolic,
            if last_attempt {
                hierarchy.take()
            } else {
                hierarchy.clone()
            },
            None,
            ignored_loops,
            true_loops,
            four_state,
            parallel,
            trace_options,
            trace.as_deref_mut(),
            &mut loop_members,
        );
        checkpoint!("schedule_symbolic_rtl");
        let error = match scheduled {
            Ok(mut scheduled) => {
                let lookup = &scheduled.scheduled.frontend_lookup;
                if !string_fields.is_empty() {
                    for (&instance_id, module_id) in &lookup.instance_module {
                        for &(var_id, ref bits) in
                            string_fields.get(module_id).into_iter().flatten()
                        {
                            if let Some(address) =
                                lookup.state_address(&celox_frontend_core::SourceAddr {
                                    instance_id,
                                    var_id,
                                })
                            {
                                scheduled
                                    .scheduled
                                    .design
                                    .embedded_strings
                                    .insert(address, bits.to_vec());
                            }
                        }
                    }
                }
                if dump_ports {
                    for (&instance_id, module_id) in &lookup.instance_module {
                        if let Some(ports) = ports.get(module_id) {
                            let mut resolved = Vec::with_capacity(ports.len());
                            for port in ports {
                                let address = lookup
                                    .state_address(&celox_frontend_core::SourceAddr {
                                        instance_id,
                                        var_id: port.address,
                                    })
                                    .ok_or_else(|| {
                                        sv::AnalyzerError::Unsupported(
                                            "missing EVCD port address".into(),
                                        )
                                    })?;
                                resolved.push(celox_design::EvcdPort {
                                    address,
                                    name: port.name.clone(),
                                    range: port.range,
                                    output: port.output,
                                    strengths: port.strengths,
                                });
                            }
                            scheduled
                                .scheduled
                                .design
                                .evcd_ports
                                .insert(instance_id, resolved);
                        }
                    }
                }
                if *published
                    && let (Some(compiler), Some(ids)) = (tier.as_deref_mut(), &identities)
                {
                    compiler.bind(ids.bind(&kernels, &scheduled)?);
                }
                return Ok(Some(Lowered::Scheduled(scheduled)));
            }
            Err(error) => error,
        };
        if !candidates.demote(&loop_members, &mut demoted) {
            return Err(error.into());
        }
        module_ids.clone_from(&initial_module_ids);
    }
}

/// Preserve the declared index range and the drive strengths used for EVCD.
pub(super) fn evcd_ports(
    module: &sv::ir::Module,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    variables: &HashMap<SourceVarId, SvVariable>,
    port_order: &[SourceVarId],
) -> Vec<celox_design::EvcdPort<SourceVarId>> {
    let drivers = drivers::ModuleDrivers::new(module, constants, parameter_types);
    port_order
        .iter()
        .map(|&address| {
            let variable = &variables[&address];
            let name = variable.path.join(".");
            let port = module.ports().iter().find(|p| p.name() == name);
            let output = variable.kind == VariableKind::Output;
            let strengths = port.and_then(|port| {
                if !variable.array_dims.is_empty()
                    || variable.value_kind != celox_design::ValueKind::Bits
                    || variable.float.is_some()
                    || variable.packed_ranges.len() > 1
                {
                    return None;
                }
                let strength = match variable.kind {
                    VariableKind::Input | VariableKind::Output if !port.is_net() => {
                        sv::ir::DriveStrength::STRONG
                    }
                    VariableKind::Output => match drivers.continuous(&name).as_slice() {
                        [(process, None)] => module.comb_processes()[*process]
                            .drive_strength()
                            .unwrap_or(sv::ir::DriveStrength::STRONG),
                        _ => return None,
                    },
                    _ => return None,
                };
                Some((strength.zero, strength.one))
            });
            let range = variable
                .packed_ranges
                .first()
                .copied()
                .or_else(|| (variable.width > 1).then(|| (variable.width as i128 - 1, 0)));
            celox_design::EvcdPort {
                address,
                name,
                range,
                output,
                strengths,
            }
        })
        .collect()
}

/// The `always @*` and equivalent explicit-list processes not yet demoted,
/// by module, with what demoting those that drive a range of a
/// combinational loop reads of their lowered modules, which scheduling runs
/// without.
struct LevelListCandidates {
    modules: HashMap<ModuleId, ModuleCandidates>,
}

struct ModuleCandidates {
    /// The module's specialization, by which its demotions are kept.
    key: LoweredSvModuleKey,
    /// The processes by creation order, each with the names it assigns.
    processes: Vec<(usize, HashSet<String>)>,
    /// The name of each variable that a process assigns by its name: the
    /// first of the module's signal names that denote the variable.
    names: HashMap<SourceVarId, String>,
}

impl LevelListCandidates {
    fn of(
        lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
        module_ids: &HashMap<LoweredSvModuleKey, ModuleId>,
        demoted: &HashMap<LoweredSvModuleKey, HashSet<usize>>,
    ) -> Self {
        let keys: HashMap<ModuleId, &LoweredSvModuleKey> =
            module_ids.iter().map(|(key, &id)| (id, key)).collect();
        let mut modules = HashMap::default();
        for (module_id, lowered) in lowered_modules {
            let Some(&key) = keys.get(module_id) else {
                continue;
            };
            let demoted = level_list_demotions(demoted, key);
            let scan = DriverScan::of(&lowered.source);
            let processes: Vec<(usize, HashSet<String>)> = lowered
                .source
                .comb_processes()
                .iter()
                .filter(|process| {
                    process.kind() == sv::ir::CombProcessKind::AlwaysStar
                        && !demoted.contains(&process.creation_order())
                })
                .map(|process| {
                    let mut assigned = HashSet::default();
                    scan.body(
                        &mut |lvalue| {
                            assigned.insert(lvalue.name().to_string());
                        },
                        process.body(),
                    );
                    (process.creation_order(), assigned)
                })
                .collect();
            if processes.is_empty() {
                continue;
            }
            let mut first = HashMap::default();
            for (name, &id) in &lowered.signal_names {
                first.entry(id).or_insert(name);
            }
            let names = first
                .into_iter()
                .filter(|(_, name)| {
                    processes
                        .iter()
                        .any(|(_, assigned)| assigned.contains(name.as_str()))
                })
                .map(|(id, name)| (id, name.clone()))
                .collect();
            modules.insert(
                *module_id,
                ModuleCandidates {
                    key: key.clone(),
                    processes,
                    names,
                },
            );
        }
        Self { modules }
    }

    /// Whether no process is left to demote.
    fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Demote the processes which drive a range of a combinational loop.
    /// Return whether one was.
    fn demote(
        &self,
        loop_members: &[celox_frontend_core::symbolic::assembly::LoopMember],
        demoted: &mut HashMap<LoweredSvModuleKey, HashSet<usize>>,
    ) -> bool {
        let mut changed = false;
        for (module_id, member) in loop_members {
            let Some(module) = self.modules.get(module_id) else {
                continue;
            };
            let Some(name) = module.names.get(&member.id) else {
                continue;
            };
            for (creation_order, assigned) in &module.processes {
                if assigned.contains(name) {
                    changed |= demoted
                        .entry(module.key.clone())
                        .or_default()
                        .insert(*creation_order);
                }
            }
        }
        changed
    }
}

/// The specialization an interconnect specialization's clone is made from:
/// its key without the instance it is made for.
fn cloned_from(key: &LoweredSvModuleKey) -> LoweredSvModuleKey {
    let mut original = key.clone();
    original.interconnect_descriptor.clear();
    original
}

/// The level lists demoted in the specialization `key`: a clone of an
/// interconnect specialization has those of the specialization it is made
/// from, whose lowering it copies, and its own.
fn level_list_demotions(
    demoted: &HashMap<LoweredSvModuleKey, HashSet<usize>>,
    key: &LoweredSvModuleKey,
) -> HashSet<usize> {
    let mut lists = demoted.get(key).cloned().unwrap_or_default();
    if !key.interconnect_descriptor.is_empty()
        && let Some(original) = demoted.get(&cloned_from(key))
    {
        lists.extend(original);
    }
    lists
}

/// Whether a module of `analyses` or the state of a package of `packages`
/// can construct a covergroup (IEEE 1800-2023 19.3). A design in which none
/// can has no covergroup instance.
pub(super) fn constructs_covergroups<'a>(
    mut analyses: impl Iterator<Item = &'a sv::ir::Ir>,
    packages: &sv::Packages,
    design: &sv::Design,
) -> bool {
    analyses.any(|ir| {
        ir.modules()
            .iter()
            .any(sv::ir::Module::constructs_covergroup)
    }) || packages.states_construct_covergroups(design)
}

/// The overrides that the module classes of `analyses` export (see
/// `sv::ir::ExportedOverride`), those of one override merged.
pub(super) fn exported_overrides<'a>(
    analyses: impl Iterator<Item = &'a sv::ir::Ir> + Clone,
) -> Result<Vec<sv::ir::ExportedOverride>, sv::AnalyzerError> {
    let modules = analyses.flat_map(|ir| ir.modules());
    let taken: HashSet<String> = modules
        .clone()
        .flat_map(|module| module.subroutines())
        .map(|subroutine| subroutine.name.clone())
        .collect();
    sv::ir::merge_overrides(
        modules.flat_map(|module| module.exported_overrides().iter().cloned()),
        &taken,
    )
}

/// Populate `SymbolicVariable::source` from the SV IR's port and signal sites
/// so scheduler diagnostics (combinational loops, multiple drivers) point at
/// the offending declarations in the original SystemVerilog sources.
fn attach_variable_sources(
    sources: &[(&str, &Path)],
    lowered_modules: &HashMap<ModuleId, LoweredSvModule>,
    modules: &mut HashMap<ModuleId, SimModule>,
) {
    let mut texts: HashMap<std::path::PathBuf, Option<std::sync::Arc<str>>> = HashMap::default();
    let mut resolve = |span: &sv::ir::SourceSpan| -> Option<SourceLocation> {
        let text = texts
            .entry(span.path.clone())
            .or_insert_with(|| {
                sources
                    .iter()
                    .find(|(_, path)| *path == span.path)
                    .map(|(code, _)| std::sync::Arc::from(*code))
                    .or_else(|| {
                        std::fs::read_to_string(&span.path)
                            .ok()
                            .map(std::sync::Arc::from)
                    })
            })
            .clone()?;
        let start = span.start.min(text.len());
        let end = span.end.clamp(start, text.len());
        let len = if end > start {
            end - start
        } else {
            usize::from(start < text.len())
        };
        Some(SourceLocation {
            path: span.path.display().to_string(),
            text,
            span: miette::SourceSpan::new(start.into(), len),
        })
    };

    for (module_id, sim_module) in modules.iter_mut() {
        let Some(lowered) = lowered_modules.get(module_id) else {
            continue;
        };
        let mut sites: HashMap<&str, &sv::ir::SourceSpan> = HashMap::default();
        for port in lowered.source.ports() {
            if let Some(site) = port.site() {
                sites.insert(port.name(), site);
            }
        }
        for signal in lowered.source.signals() {
            if let Some(site) = signal.site() {
                sites.insert(signal.name(), site);
            }
        }
        for var in sim_module.variables.values_mut() {
            if var.source.is_some() {
                continue;
            }
            if let Some(name) = var.path.first().map(String::as_str)
                && let Some(site) = sites.get(name)
            {
                var.source = resolve(site);
            }
        }
    }
}
