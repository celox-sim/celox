//! Relocating the units of every instance into the global design.

mod sampled;

use super::*;
use crate::symbolic::artifact::{EdgeEvaluation, SymbolicProcess};
use celox_sir::{BlockId, RegisterId};
use celox_slt::next_state::{NextStateForm, Publication, lower_transition};

pub(super) type EventEvaluations =
    HashMap<AbsoluteAddr, Vec<EdgeEvaluation<AbsoluteAddr, RegionedAbsoluteAddr>>>;

pub(super) use crate::shared::scopes::{HomeNames, elaborated_scope_name};

pub(super) fn flatten_with_trace(
    module: &SimModule,
    path: &InstancePath,
    instance_ids: &HashMap<InstancePath, InstanceId>,
    global_boundaries: &HashMap<AbsoluteAddr, BTreeSet<usize>>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
    arena: &mut SLTNodeArena<AbsoluteAddr>,
    bindings: &PackageBindings,
    trace_opts: &FrontendTraceOptions,
    mut trace: Option<&mut FrontendTrace>,
) -> Result<RelocationModule, celox_slt::SLTNodeFactsError> {
    let flattened = flattening::flatten_module(
        module,
        path,
        instance_ids,
        global_boundaries,
        unpacked_element_widths,
        arena,
        &|instance_id, var_id| bindings.locate(instance_id, var_id),
    )?;

    if let Some(trace) = trace.as_deref_mut()
        && trace_opts.pre_atomized_comb_blocks
    {
        match &mut trace.pre_atomized_comb_blocks {
            Some((blocks, trace_arena)) => {
                blocks.extend(flattened.pre_atomized_comb_blocks);
                *trace_arena = arena.clone();
            }
            slot @ None => *slot = Some((flattened.pre_atomized_comb_blocks, arena.clone())),
        }
    }

    if let Some(trace) = trace
        && trace_opts.atomized_comb_blocks
    {
        match &mut trace.atomized_comb_blocks {
            Some((blocks, trace_arena)) => {
                blocks.extend(flattened.relocation.comb_blocks.iter().cloned());
                *trace_arena = arena.clone();
            }
            slot @ None => {
                *slot = Some((flattened.relocation.comb_blocks.clone(), arena.clone()));
            }
        }
    }

    Ok(flattened.relocation)
}

pub(super) fn remap_for_fold_runtime_event_sites<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    start: usize,
    runtime_event_site_map: &HashMap<u32, u32>,
) -> Result<(), ParserError> {
    arena
        .remap_for_fold_effect_sites(start..arena.len(), |site_id, fatal_error_code| {
            Ok(runtime_event_site_map.get(&site_id).map(|&global_site| {
                (
                    global_site,
                    fatal_error_code.map(|_| i64::from(global_site)),
                )
            }))
        })
        .map_err(|error| {
            ParserError::illegal_context(
                "ForFold runtime-event relocation",
                error.to_string(),
                None,
            )
        })
}

/// The design's numbers of the functions an instance's units call: its own
/// copies of its module's functions from `base` on, then the functions its
/// module imports (see [`SimModule::imported_functions`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct FunctionIds<'a> {
    pub(super) base: u32,
    pub(super) local: u32,
    pub(super) imported: &'a [u32],
}

impl FunctionIds<'_> {
    /// The design's number of the module's function `id`.
    pub(super) fn global(self, id: u32) -> u32 {
        match id.checked_sub(self.local) {
            Some(imported) => self.imported[imported as usize],
            None => self.base + id,
        }
    }
}

pub(super) fn relocate_executation_unit_with_errors<A, B>(
    eu: &ExecutionUnit<A>,
    f: &impl Fn(&A) -> B,
    runtime_error_codes: &HashMap<i64, i64>,
    runtime_event_sites: &HashMap<u32, u32>,
    extern_functions: &HashMap<u32, u32>,
    function_base: FunctionIds<'_>,
) -> ExecutionUnit<B> {
    let mut unit = ExecutionUnit {
        entry_block_id: eu.entry_block_id,
        blocks: eu
            .blocks
            .iter()
            .map(|(&id, block)| {
                (
                    id,
                    BasicBlock {
                        id: block.id,
                        instructions: block
                            .instructions
                            .iter()
                            .map(|inst| inst.map_addr(f))
                            .collect(),
                        params: block.params.clone(),
                        terminator: block.terminator.clone(),
                    },
                )
            })
            .collect(),
        register_map: eu.register_map.clone(),
    };
    relocate_ids(
        &mut unit,
        runtime_error_codes,
        runtime_event_sites,
        extern_functions,
        function_base,
    );
    unit
}

/// Module-local identifiers use the same numbering for borrowed kernels
/// and for functions that move into their last instance.
fn relocate_ids<A>(
    unit: &mut ExecutionUnit<A>,
    runtime_error_codes: &HashMap<i64, i64>,
    runtime_event_sites: &HashMap<u32, u32>,
    extern_functions: &HashMap<u32, u32>,
    function_base: FunctionIds<'_>,
) {
    for block in unit.blocks.values_mut() {
        if let SIRTerminator::Error(code) = &mut block.terminator {
            *code = runtime_error_codes.get(code).copied().unwrap_or(*code);
        }
        for inst in &mut block.instructions {
            match inst {
                SIRInstruction::RuntimeEvent { site_id, .. }
                | SIRInstruction::CombCaptureEvent { site_id, .. } => {
                    *site_id = runtime_event_sites
                        .get(site_id)
                        .copied()
                        .unwrap_or(*site_id);
                }
                // The heap helper is outside the module's extern function table.
                SIRInstruction::ExternCall { func, .. }
                    if !celox_sir::extern_abi::is_heap_helper(*func) =>
                {
                    *func = extern_functions[func];
                }
                SIRInstruction::Call { function, .. } => {
                    function.0 = function_base.global(function.0);
                }
                _ => {}
            }
        }
    }
}

pub(super) fn relocate_units(
    bindings: &PackageBindings,
    expanded: &HashMap<InstancePath, InstanceId>,
    instance_modules: &HashMap<InstanceId, ModuleId>,
    modules: &mut HashMap<ModuleId, SimModule>,
    root_name: &str,
    indexed_instances: &HashSet<InstanceId>,
    global_boundaries: &HashMap<AbsoluteAddr, std::collections::BTreeSet<usize>>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
    clock_domains: &HashMap<AbsoluteAddr, AbsoluteAddr>,
    parallel_ff_units: Option<
        &mut HashMap<AbsoluteAddr, Vec<(InstanceId, FfPart<RegionedAbsoluteAddr>)>>,
    >,
    split_commits: &mut SplitCommits,
    four_state: bool,
    trace_opts: &crate::FrontendTraceOptions,
    trace: &mut Option<&mut crate::FrontendTrace>,
    startup_ready: Option<AbsoluteAddr>,
    homes: &HomeNames<'_>,
) -> Result<
    (
        SLTNodeArena<AbsoluteAddr>,
        ScheduledUpdates,
        EventEvaluations,
        HashMap<InstanceId, FfRuntimeRelocation>,
        Vec<celox_slt::LogicPath<AbsoluteAddr>>,
        Vec<CombObserver<AbsoluteAddr>>,
        HashMap<i64, RuntimeErrorInfo<AbsoluteAddr>>,
        Vec<RuntimeEventSite>,
        Vec<ExternFunction>,
        i64,
        Vec<RelocatedProcess>,
        (
            Vec<celox_sir::FunctionUnit<RegionedAbsoluteAddr>>,
            Vec<celox_design::FunctionFrame>,
        ),
    ),
    ParserError,
> {
    let mut global_arena = SLTNodeArena::<AbsoluteAddr>::new();
    let mut processes = Vec::new();
    let mut updates = ScheduledUpdates::default();
    let mut evaluations = EventEvaluations::default();
    let mut ff_runtime_relocations = HashMap::default();
    let mut comb_blocks = Vec::new();
    let mut comb_observers = Vec::new();
    let mut runtime_errors = HashMap::default();
    let mut runtime_event_sites = Vec::new();
    let mut extern_functions = Vec::<ExternFunction>::new();
    let mut extern_function_indices = HashMap::<String, usize>::default();
    let mut next_runtime_error_code = 2000;
    let mut functions = Vec::new();
    let mut function_frames = Vec::new();
    let mut parallel_ff_units = parallel_ff_units;
    let mut has_active_startup_process = false;
    let mut startup_statuses = Vec::new();
    for id in expanded.values() {
        for process in &modules[&instance_modules[id]].processes {
            // Only automatically started procedures participate in the
            // time-zero barrier (IEEE 1800-2023 9.2.2.2). Final procedures
            // wait for termination, and callable kernels wait for a caller;
            // neither can release a startup dependency.
            if !matches!(
                process.slots.kind,
                celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Regular
            ) {
                continue;
            }
            // A Regular process whose entry immediately suspends on a
            // constant positive delay (e.g. `always #5 clk = ~clk;`) or
            // completes without touching state cannot observe or mutate
            // time-zero combinational values before yielding, so it
            // alone does not require gating symbolic `always_comb` /
            // `always_latch` paths before `run_until`.
            if process.slots.kind == celox_design::ProcessKind::Initializer
                || !defers_before_state_access(process)
            {
                has_active_startup_process = true;
            }
            startup_statuses.push(bindings.locate(*id, process.slots.status));
        }
    }
    startup_statuses.sort();
    startup_statuses.dedup();
    let startup_decl =
        (startup_ready.is_some() && !startup_statuses.is_empty() && has_active_startup_process)
            .then(|| StartupDeclInfo::collect(bindings, instance_modules, modules));
    let mut gated_startup = false;
    let imported = imported_function_ids(expanded, instance_modules, modules)?;

    // Number imports before consuming the first body. Keep a module's
    // templates through all but its last instance in relocation order.
    // A package has only one instance and can release each function as
    // soon as its global copy is ready.
    let last: HashMap<_, _> = if modules.values().any(|m| !m.functions.is_empty()) {
        expanded
            .values()
            .map(|&id| (instance_modules[&id], id))
            .collect()
    } else {
        HashMap::default()
    };
    for (path, id) in expanded {
        let module_id = &instance_modules[id];
        let sim_module = modules.get_mut(module_id).expect("expanded module");
        let function_base = FunctionIds {
            base: u32::try_from(functions.len()).map_err(|_| {
                ParserError::illegal_context(
                    "function relocation",
                    "function count exceeds u32",
                    None,
                )
            })?,
            local: sim_module.functions.len() as u32,
            imported: imported.get(id).map_or(&[], Vec::as_slice),
        };
        let owned =
            (last.get(module_id) == Some(id)).then(|| std::mem::take(&mut sim_module.functions));
        let instance = number_instance(
            path,
            id,
            sim_module,
            bindings,
            clock_domains,
            root_name,
            expanded,
            indexed_instances,
            &mut next_runtime_error_code,
            &mut runtime_errors,
            &mut ff_runtime_relocations,
            &mut extern_function_indices,
            &mut extern_functions,
            &mut runtime_event_sites,
            function_base,
            homes,
        )?;
        relocate_functions(&instance, owned, &mut functions);
        // The callees of each copy are the copies in the same instance.
        let rebase = |calls: &[celox_design::CallResume]| {
            calls
                .iter()
                .map(|call| celox_design::CallResume {
                    function: function_base.global(call.function),
                    ..*call
                })
                .collect::<Vec<_>>()
        };
        function_frames.extend(sim_module.function_frames.iter().map(|frame| {
            celox_design::FunctionFrame {
                calls: rebase(&frame.calls),
                ..frame.clone()
            }
        }));

        // Lane-partitioning units of every trigger group: its independently
        // lowered parts when present, otherwise its whole evaluate/apply pair.
        if let Some(parallel_ff_units) = parallel_ff_units.as_deref_mut() {
            relocate_parallel_ff_parts(
                &instance,
                parallel_ff_units,
                unpacked_element_widths,
                four_state,
            )?;
        }

        relocate_comb_logic(
            &instance,
            path,
            expanded,
            global_boundaries,
            unpacked_element_widths,
            four_state,
            trace_opts,
            trace,
            startup_ready,
            &startup_statuses,
            startup_decl.as_ref(),
            &mut global_arena,
            &mut comb_blocks,
            &mut comb_observers,
            &mut gated_startup,
        )?;

        // Relocate sequential blocks for this instance
        relocate_event_evaluations(&instance, &mut evaluations, &mut global_arena)?;

        relocate_processes(&instance, &rebase, &mut processes);

        relocate_publications(&instance, split_commits, &mut updates);
    }
    if let Some(ready) = startup_ready.filter(|_| gated_startup) {
        comb_blocks.push(startup_ready_path(
            &mut global_arena,
            &startup_statuses,
            ready,
        )?);
    }
    Ok((
        global_arena,
        updates,
        evaluations,
        ff_runtime_relocations,
        comb_blocks,
        comb_observers,
        runtime_errors,
        runtime_event_sites,
        extern_functions,
        next_runtime_error_code,
        {
            // Instances are numbered in elaboration order, so this is the
            // order processes start in at time zero.
            processes.sort_unstable_by_key(|(key, _)| *key);
            processes.into_iter().map(|(_, process)| process).collect()
        },
        (functions, function_frames),
    ))
}

/// An instance being relocated, with the global numbers of the runtime
/// errors, event sites, extern functions and functions it declares.
struct InstanceRelocation<'a> {
    id: &'a InstanceId,
    sim_module: &'a SimModule,
    bindings: &'a PackageBindings,
    clock_domains: &'a HashMap<AbsoluteAddr, AbsoluteAddr>,
    runtime_error_codes: HashMap<i64, i64>,
    runtime_event_site_map: HashMap<u32, u32>,
    extern_function_map: HashMap<u32, u32>,
    function_base: FunctionIds<'a>,
    scope: String,
}

/// Place the flip-flop access summaries of instance `id` and give its
/// runtime errors, extern functions, runtime event sites and functions
/// their numbers in the design.
fn number_instance<'a>(
    path: &InstancePath,
    id: &'a InstanceId,
    sim_module: &'a SimModule,
    bindings: &'a PackageBindings,
    clock_domains: &'a HashMap<AbsoluteAddr, AbsoluteAddr>,
    root_name: &str,
    expanded: &HashMap<InstancePath, InstanceId>,
    indexed_instances: &HashSet<InstanceId>,
    next_runtime_error_code: &mut i64,
    runtime_errors: &mut HashMap<i64, RuntimeErrorInfo<AbsoluteAddr>>,
    ff_runtime_relocations: &mut HashMap<InstanceId, FfRuntimeRelocation>,
    extern_function_indices: &mut HashMap<String, usize>,
    extern_functions: &mut Vec<ExternFunction>,
    runtime_event_sites: &mut Vec<RuntimeEventSite>,
    function_base: FunctionIds<'a>,
    homes: &HomeNames<'_>,
) -> Result<InstanceRelocation<'a>, ParserError> {
    let runtime_event_site_base = u32::try_from(runtime_event_sites.len()).map_err(|_| {
        ParserError::illegal_context(
            "FF runtime-event relocation",
            "runtime event site count exceeds u32",
            None,
        )
    })?;
    let mut runtime_error_codes = HashMap::default();
    for (&local_code, info) in &sim_module.runtime_errors {
        let global_code = *next_runtime_error_code;
        *next_runtime_error_code += 1;
        runtime_error_codes.insert(local_code, global_code);
        runtime_errors.insert(
            global_code,
            RuntimeErrorInfo {
                message: info.message.clone(),
                signals: info
                    .signals
                    .iter()
                    .filter(|var_id| sim_module.variables.contains_key(var_id))
                    .map(|&var_id| bindings.locate(*id, var_id))
                    .collect(),
            },
        );
    }
    ff_runtime_relocations.insert(
        *id,
        FfRuntimeRelocation {
            error_codes: runtime_error_codes.clone(),
            event_site_base: runtime_event_site_base,
        },
    );
    // Extern functions are shared by C symbol name across instances, and
    // every import of one name must declare the same prototype. A name is
    // isolated only if every import of it is.
    let mut extern_function_map = HashMap::default();
    for (local, function) in sim_module.extern_functions.iter().enumerate() {
        let global = match extern_function_indices.get(&function.name).copied() {
            Some(global) if extern_functions[global].signature != function.signature => {
                return Err(ParserError::ExternSignatureMismatch {
                    name: function.name.clone(),
                    first: extern_functions[global].to_string(),
                    second: function.to_string(),
                });
            }
            Some(global) => {
                let shared: &mut celox_design::ExternFunction = &mut extern_functions[global];
                shared.isolated &= function.isolated;
                global
            }
            None => {
                extern_function_indices.insert(function.name.clone(), extern_functions.len());
                extern_functions.push(function.clone());
                extern_functions.len() - 1
            }
        };
        extern_function_map.insert(local as u32, global as u32);
    }
    let mut runtime_event_site_map = HashMap::default();
    let scope = elaborated_scope_name(root_name, path, expanded, indexed_instances);
    let site_base = runtime_event_sites.len() as u32;
    for (local_site, site) in sim_module.runtime_event_sites.iter().enumerate() {
        let global_site = runtime_event_sites.len() as u32;
        runtime_event_site_map.insert(local_site as u32, global_site);
        let mut site = site.clone();
        // A copied subroutine's site names the instance it belongs to.
        site.scope = Some(
            site.home
                .take()
                .and_then(|home| homes.resolve(path, &home))
                .unwrap_or_else(|| scope.clone()),
        );
        // A deferred action names the flush point of its process in the
        // same instance.
        if let Some(celox_design::DeferredSite::Action { queue, .. }) = &mut site.deferred {
            *queue += site_base;
        }
        runtime_event_sites.push(site);
    }
    Ok(InstanceRelocation {
        id,
        sim_module,
        bindings,
        clock_domains,
        runtime_error_codes,
        runtime_event_site_map,
        extern_function_map,
        function_base,
        scope,
    })
}

/// The design's numbers of the functions that the modules of the instances
/// import (see [`SimModule::imported_functions`]), by instance: those of
/// the home module's one instance. The instances place their copies in the
/// order of `expanded`, as [`relocate_units`] relocates them.
fn imported_function_ids(
    expanded: &HashMap<InstancePath, InstanceId>,
    instance_modules: &HashMap<InstanceId, ModuleId>,
    modules: &HashMap<ModuleId, SimModule>,
) -> Result<HashMap<InstanceId, Vec<u32>>, ParserError> {
    let mut imported = HashMap::default();
    if modules
        .values()
        .all(|module| module.imported_functions.is_empty())
    {
        return Ok(imported);
    }
    let mut bases = HashMap::default();
    let mut homes: HashMap<ModuleId, Option<InstanceId>> = HashMap::default();
    let mut next = 0u32;
    for id in expanded.values() {
        let module_id = instance_modules[id];
        bases.insert(*id, next);
        next += modules[&module_id].functions.len() as u32;
        homes
            .entry(module_id)
            .and_modify(|home| *home = None)
            .or_insert(Some(*id));
    }
    for id in expanded.values() {
        let module = &modules[&instance_modules[id]];
        if module.imported_functions.is_empty() {
            continue;
        }
        let ids = module
            .imported_functions
            .iter()
            .map(|&(home, function)| {
                let instance = homes.get(&home).copied().flatten().ok_or_else(|| {
                    ParserError::illegal_context(
                        "function relocation",
                        format!(
                            "module `{}` imports a function of a module without exactly one instance",
                            module.name
                        ),
                        None,
                    )
                })?;
                Ok(bases[&instance] + function)
            })
            .collect::<Result<Vec<_>, ParserError>>()?;
        imported.insert(*id, ids);
    }
    Ok(imported)
}

/// Relocate the functions of the instance; each copy is its own function.
fn relocate_functions(
    instance: &InstanceRelocation<'_>,
    owned: Option<Vec<celox_sir::FunctionUnit<RegionedVarAddr>>>,
    functions: &mut Vec<celox_sir::FunctionUnit<RegionedAbsoluteAddr>>,
) {
    let &InstanceRelocation {
        id,
        sim_module,
        bindings,
        function_base,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    // A frame slot belongs to this instance, even if a package or
    // hierarchy binding maps a state object with the same local ID.
    let locate = |addr: RegionedVarAddr| {
        if addr.region == celox_design::FRAME_REGION {
            RegionedAbsoluteAddr {
                region: addr.region,
                instance_id: *id,
                var_id: addr.var_id,
            }
        } else {
            bindings.locate_regioned(addr.region, *id, addr.var_id)
        }
    };
    let relocate = |function: celox_sir::FunctionUnit<RegionedVarAddr>| {
        let mut global = function.into_map_addr(locate);
        relocate_ids(
            &mut global.unit,
            runtime_error_codes,
            runtime_event_site_map,
            extern_function_map,
            function_base,
        );
        global
    };
    if let Some(owned) = owned {
        functions.extend(owned.into_iter().map(relocate));
    } else {
        functions.extend(sim_module.functions.iter().cloned().map(relocate));
    }
}

/// Relocate the lane-partitioning units of every trigger group of the
/// instance into `parallel_ff_units`, by event.
fn relocate_parallel_ff_parts(
    instance: &InstanceRelocation<'_>,
    parallel_ff_units: &mut HashMap<AbsoluteAddr, Vec<(InstanceId, FfPart<RegionedAbsoluteAddr>)>>,
    element_widths: &HashMap<AbsoluteAddr, usize>,
    four_state: bool,
) -> Result<(), ParserError> {
    let &InstanceRelocation {
        id,
        sim_module,
        bindings,
        clock_domains,
        function_base,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    let relocate = |unit: &ExecutionUnit<RegionedVarAddr>| {
        relocate_executation_unit_with_errors(
            unit,
            &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
            runtime_error_codes,
            runtime_event_site_map,
            extern_function_map,
            function_base,
        )
    };
    let mut trigger_sets = sim_module.event_bodies.keys().collect::<Vec<_>>();
    trigger_sets.sort_unstable();
    for trigger_set in trigger_sets {
        let parts = match sim_module.parallel_ff_parts.get(trigger_set) {
            Some(parts) => parts
                .iter()
                .map(|part| part.map_units(relocate))
                .collect::<Vec<_>>(),
            None => {
                let body = &sim_module.event_bodies[trigger_set];
                let evaluate = if let Some(sample) = &body.sample {
                    relocate(sample)
                } else if let Some(plan) = sim_module.next_state.evaluations.get(trigger_set) {
                    let parts = plan
                        .iter()
                        .map(|batch| match batch {
                            EdgeEvaluation::Procedure(unit) => Ok(relocate(unit)),
                            EdgeEvaluation::Graph(form) => {
                                let mut arena = SLTNodeArena::new();
                                let form = form
                                    .relocate(&sim_module.arena, &mut arena, &|var| {
                                        bindings.locate(*id, *var)
                                    })
                                    .map_err(|e| {
                                        ParserError::illegal_context(
                                            "parallel event",
                                            e.to_string(),
                                            None,
                                        )
                                    })?;
                                lower_transition(
                                    &arena,
                                    &form,
                                    Publication::Deferred,
                                    four_state,
                                    |addr, region| {
                                        RegionedAbsoluteAddr::from_absolute_addr(region, addr)
                                    },
                                    element_widths,
                                )
                                .map_err(|e| {
                                    ParserError::illegal_context("parallel event", e, None)
                                })
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if parts.is_empty() {
                        continue;
                    }
                    celox_sir::merge_sir_eus(&parts).0
                } else {
                    continue;
                };
                vec![FfPart {
                    evaluate,
                    apply: relocate(&body.publish),
                }]
            }
        };
        let canonical = |var_id| {
            let address = bindings.locate(*id, var_id);
            clock_domains.get(&address).copied().unwrap_or(address)
        };
        let events = std::iter::once(canonical(trigger_set.clock))
            .chain(trigger_set.resets.iter().map(|&reset| canonical(reset)))
            .collect::<BTreeSet<_>>();
        for event in events {
            parallel_ff_units
                .entry(event)
                .or_default()
                .extend(parts.iter().cloned().map(|part| (*id, part)));
        }
    }
    Ok(())
}

/// Static declaration values and variable metadata used to gate symbolic
/// `always_comb`/`always_latch` paths behind `startup_ready` without turning
/// pure combinational outputs into retained latches.
struct StartupDeclInfo {
    decl_map: HashMap<AbsoluteAddr, Vec<InitialStateData>>,
    var_meta: HashMap<AbsoluteAddr, (bool, bool, bool)>,
    runtime_or_initial_written: HashSet<AbsoluteAddr>,
    has_opaque_initializer: bool,
}

impl StartupDeclInfo {
    fn collect(
        bindings: &PackageBindings,
        instance_modules: &HashMap<InstanceId, ModuleId>,
        modules: &HashMap<ModuleId, SimModule>,
    ) -> Self {
        let mut instances: Vec<_> = instance_modules.iter().collect();
        instances.sort_unstable_by_key(|(instance_id, _)| instance_id.0);
        let mut decl_map: HashMap<AbsoluteAddr, Vec<InitialStateData>> = HashMap::default();
        let mut var_meta: HashMap<AbsoluteAddr, (bool, bool, bool)> = HashMap::default();
        let mut runtime_or_initial_written: HashSet<AbsoluteAddr> = HashSet::default();
        let mut has_opaque_initializer = false;

        for &(&instance_id, module_id) in &instances {
            let module = &modules[module_id];
            for (&var_id, var) in &module.variables {
                let local = AbsoluteAddr {
                    instance_id,
                    var_id,
                };
                if bindings.is_bound(&local) {
                    continue;
                }
                let addr = bindings.locate(instance_id, var_id);
                var_meta.insert(
                    addr,
                    (
                        var.metadata.is_4state,
                        var.signed,
                        var.metadata.value_kind == celox_design::ValueKind::Bits,
                    ),
                );
            }
            for init in &module.declaration_initial_memory_values {
                let local = AbsoluteAddr {
                    instance_id,
                    var_id: init.address,
                };
                if bindings.is_bound(&local) {
                    continue;
                }
                let addr = bindings.locate(instance_id, init.address);
                decl_map.entry(addr).or_default().push(init.data.clone());
            }
            for init in &module.folded_initial_memory_values {
                runtime_or_initial_written.insert(bindings.locate(instance_id, init.address));
            }
            for process in &module.processes {
                if !matches!(
                    process.slots.kind,
                    celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Regular
                ) {
                    continue;
                }
                for block in process.kernel.blocks.values() {
                    for inst in &block.instructions {
                        match inst.state_writes().objects() {
                            Some(objs) => {
                                for written in objs {
                                    runtime_or_initial_written
                                        .insert(bindings.locate(instance_id, written.var_id));
                                }
                            }
                            None => {
                                has_opaque_initializer = true;
                            }
                        }
                    }
                }
            }
        }
        Self {
            decl_map,
            var_meta,
            runtime_or_initial_written,
            has_opaque_initializer,
        }
    }

    fn var_signed(&self, addr: AbsoluteAddr) -> bool {
        self.var_meta
            .get(&addr)
            .is_some_and(|&(_, signed, _)| signed)
    }

    /// Return the static declaration-time `(value, mask)` bits for `atom` when
    /// it is provably unmutated by runtime initializers or `initial` blocks.
    fn static_decl_slice(
        &self,
        atom: VarAtomBase<AbsoluteAddr>,
        four_state: bool,
    ) -> Option<(BigUint, BigUint)> {
        if self.has_opaque_initializer || self.runtime_or_initial_written.contains(&atom.id) {
            return None;
        }
        let &(is_4state, _, is_bits) = self.var_meta.get(&atom.id)?;
        if !is_bits {
            return None;
        }
        let source_four_state = four_state && is_4state;
        if source_four_state && !self.decl_map.contains_key(&atom.id) {
            return None;
        }
        let width = atom.access.msb - atom.access.lsb + 1;
        let mask_bits = |w: usize| -> BigUint {
            if w == 0 {
                BigUint::default()
            } else {
                (BigUint::from(1u8) << w) - BigUint::from(1u8)
            }
        };
        let all = mask_bits(width);
        let mut value = BigUint::default();
        let mut mask = BigUint::default();
        for data in self.decl_map.get(&atom.id).into_iter().flatten() {
            match data {
                InitialStateData::Packed {
                    value: incoming_value,
                    mask: incoming_mask,
                    written_mask,
                } => {
                    let written = (written_mask >> atom.access.lsb) & &all;
                    let mut iv = (incoming_value >> atom.access.lsb) & &written;
                    let mut im = (incoming_mask >> atom.access.lsb) & &written;
                    if !source_four_state {
                        iv &= &all ^ &im;
                        im = BigUint::default();
                    }
                    value = (value & (&all ^ &written)) | iv;
                    mask = (mask & (&all ^ &written)) | im;
                }
                InitialStateData::Writes(runs) => {
                    for run in runs {
                        let lo = atom.access.lsb.max(run.bit_offset);
                        let hi = (atom.access.msb + 1).min(run.bit_offset + run.bit_width);
                        if lo >= hi {
                            continue;
                        }
                        let bits = mask_bits(hi - lo);
                        let shift = lo - atom.access.lsb;
                        let written = &bits << shift;
                        let mut iv = (BigUint::from_bytes_le(&run.value_bytes)
                            >> (lo - run.bit_offset))
                            & &bits;
                        let mut im = (BigUint::from_bytes_le(&run.mask_bytes)
                            >> (lo - run.bit_offset))
                            & &bits;
                        if !source_four_state {
                            iv &= &bits ^ &im;
                            im = BigUint::default();
                        }
                        value = (value & (&all ^ &written)) | (iv << shift);
                        mask = (mask & (&all ^ &written)) | (im << shift);
                    }
                }
                InitialStateData::MemoryFile(_) | InitialStateData::String(_) => return None,
            }
        }
        Some((value, mask))
    }
}

/// Whether a `Regular` process kernel immediately suspends on a constant
/// positive delay (such as `always #5 clk = ~clk;`) or completes without
/// reading or writing any design state. Such a process cannot observe or
/// mutate time-zero combinational values before yielding.
fn defers_before_state_access(process: &SymbolicProcess) -> bool {
    if process.slots.kind != celox_design::ProcessKind::Regular || process.slots.program.is_some() {
        return false;
    }
    let slots = &process.slots;
    let is_control_slot = |var_id| {
        var_id == slots.status
            || var_id == slots.resume
            || var_id == slots.delay
            || slots.deadline == Some(var_id)
    };
    let is_pure_error_block = |block_id| {
        process.kernel.blocks.get(&block_id).is_some_and(|block| {
            matches!(block.terminator, SIRTerminator::Error(_))
                && block.instructions.iter().all(|inst| {
                    matches!(
                        inst,
                        SIRInstruction::Imm(..)
                            | SIRInstruction::Binary(..)
                            | SIRInstruction::Unary(..)
                            | SIRInstruction::Concat(..)
                            | SIRInstruction::Slice(..)
                            | SIRInstruction::Mux(..)
                    )
                })
        })
    };
    let mut block_id = BlockId(0);
    let mut visited = HashSet::default();
    let mut regs: HashMap<RegisterId, u8> = HashMap::default();
    let mut stored_status: Option<u8> = None;
    while visited.insert(block_id) && visited.len() <= 16 {
        let Some(block) = process.kernel.blocks.get(&block_id) else {
            return false;
        };
        for inst in &block.instructions {
            match inst {
                SIRInstruction::Imm(dst, val) => {
                    if val.mask.bits() == 0
                        && let Ok(code) = u8::try_from(&val.payload)
                    {
                        regs.insert(*dst, code);
                    }
                }
                SIRInstruction::Binary(..)
                | SIRInstruction::Unary(..)
                | SIRInstruction::Concat(..)
                | SIRInstruction::Slice(..)
                | SIRInstruction::Mux(..) => {}
                SIRInstruction::Store(addr, SIROffset::Static(0), _, val, triggers, indices)
                    if triggers.is_empty()
                        && indices.is_empty()
                        && is_control_slot(addr.var_id) =>
                {
                    if addr.var_id == slots.status {
                        stored_status = regs.get(val).copied();
                    }
                }
                _ => return false,
            }
        }
        match &block.terminator {
            SIRTerminator::Return => {
                let Some(code) = stored_status else {
                    return false;
                };
                if code == celox_design::ProcessStatus::Done.code() {
                    return true;
                }
                return slots.const_delays
                    && (code == celox_design::ProcessStatus::Delay.code()
                        || code == celox_design::ProcessStatus::InactiveDelay.code());
            }
            SIRTerminator::Jump(next, args) if args.is_empty() => block_id = *next,
            SIRTerminator::Branch {
                true_block: (t, t_args),
                false_block: (f, f_args),
                ..
            } if t_args.is_empty() && f_args.is_empty() => {
                if is_pure_error_block(*t) {
                    block_id = *f;
                } else if is_pure_error_block(*f) {
                    block_id = *t;
                } else {
                    return false;
                }
            }
            _ => return false,
        }
    }
    false
}

/// Whether `path` is the zero-instruction marker emitted by the SV frontend to
/// identify symbolic `always_comb`/`always_latch` outputs that must wait for
/// time-zero `initial` startup (IEEE 1800-2023 9.2.2.2, 9.2.2.3).
fn is_symbolic_after_initials_marker(path: &celox_slt::LogicPath<AbsoluteAddr>) -> bool {
    let celox_slt::LogicPathTarget::Process {
        process,
        after_initials: true,
        sensitivity_counters,
        written_excluded_inputs,
        startup: None,
        target,
        unit,
    } = &path.target
    else {
        return false;
    };
    path.sources.is_empty()
        && target.id == *process
        && target.access == BitAccess::new(0, 0)
        && sensitivity_counters.is_empty()
        && !written_excluded_inputs.is_empty()
        && written_excluded_inputs
            .iter()
            .all(|(_, saved)| saved == process)
        && unit.blocks.len() == 1
        && unit.blocks.get(&unit.entry_block_id).is_some_and(|block| {
            block.instructions.is_empty() && matches!(block.terminator, SIRTerminator::Return)
        })
}

/// Flatten the combinational logic of the instance into the arena of the
/// design and relocate its paths, observers and process units, gating the
/// units that wait for the initial processes.
fn relocate_comb_logic(
    instance: &InstanceRelocation<'_>,
    path: &InstancePath,
    expanded: &HashMap<InstancePath, InstanceId>,
    global_boundaries: &HashMap<AbsoluteAddr, std::collections::BTreeSet<usize>>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
    four_state: bool,
    trace_opts: &crate::FrontendTraceOptions,
    trace: &mut Option<&mut crate::FrontendTrace>,
    startup_ready: Option<AbsoluteAddr>,
    startup_statuses: &[AbsoluteAddr],
    startup_decl: Option<&StartupDeclInfo>,
    global_arena: &mut SLTNodeArena<AbsoluteAddr>,
    comb_blocks: &mut Vec<celox_slt::LogicPath<AbsoluteAddr>>,
    comb_observers: &mut Vec<CombObserver<AbsoluteAddr>>,
    gated_startup: &mut bool,
) -> Result<(), ParserError> {
    let &InstanceRelocation {
        sim_module,
        bindings,
        function_base,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    let arena_start = global_arena.len();
    let mut relocated_module = flatten_with_trace(
        sim_module,
        path,
        expanded,
        global_boundaries,
        unpacked_element_widths,
        global_arena,
        bindings,
        trace_opts,
        trace.as_deref_mut(),
    )?;
    remap_for_fold_runtime_event_sites(global_arena, arena_start, runtime_event_site_map)?;
    for observer in &mut relocated_module.comb_observers {
        observer.site_id = runtime_event_site_map[&observer.site_id];
        observer.activation_group = runtime_event_site_map[&observer.activation_group];
    }
    let mut symbolic_after_initials_targets: Vec<VarAtomBase<AbsoluteAddr>> = Vec::new();
    relocated_module.comb_blocks.retain(|path| {
        if is_symbolic_after_initials_marker(path) {
            if let celox_slt::LogicPathTarget::Process {
                written_excluded_inputs,
                ..
            } = &path.target
            {
                symbolic_after_initials_targets
                    .extend(written_excluded_inputs.iter().map(|(target, _)| *target));
            }
            false
        } else {
            true
        }
    });
    if !symbolic_after_initials_targets.is_empty()
        && let Some(ready) = startup_ready
        && let Some(startup_decl) = startup_decl
        && !startup_statuses.is_empty()
    {
        let ready_atom = VarAtomBase::new(ready, 0, 0);
        let ready_input = global_arena
            .alloc(celox_slt::SLTNode::Input {
                variable: ready,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .map_err(|error| {
                ParserError::illegal_context("startup readiness gate", error.to_string(), None)
            })?;
        let ready_cond = global_arena
            .alloc(celox_slt::SLTNode::Unary(
                celox_design::UnaryOp::ToTwoState,
                ready_input,
            ))
            .map_err(|error| {
                ParserError::illegal_context("startup readiness gate", error.to_string(), None)
            })?;
        for path in &mut relocated_module.comb_blocks {
            let celox_slt::LogicPathTarget::Var(target) = path.target else {
                continue;
            };
            if !symbolic_after_initials_targets
                .iter()
                .any(|gated| gated.id == target.id && gated.access.overlaps(&target.access))
            {
                continue;
            }
            let width = target.access.msb - target.access.lsb + 1;
            if global_arena.node_width(path.expr) != Some(width) {
                continue;
            }
            let already_self_retained = path
                .previous_sources
                .iter()
                .any(|source| source.id == target.id && source.access.overlaps(&target.access));
            let else_expr = if !already_self_retained
                && let Some((val, mask)) = startup_decl.static_decl_slice(target, four_state)
            {
                global_arena
                    .alloc(celox_slt::SLTNode::Constant(val, mask, width, false))
                    .map_err(|error| {
                        ParserError::illegal_context(
                            "startup readiness gate",
                            error.to_string(),
                            None,
                        )
                    })?
            } else {
                let signed = startup_decl.var_signed(target.id);
                let hold = global_arena
                    .alloc(celox_slt::SLTNode::Input {
                        variable: target.id,
                        signed,
                        index: Vec::new(),
                        access: target.access,
                    })
                    .map_err(|error| {
                        ParserError::illegal_context(
                            "startup readiness gate",
                            error.to_string(),
                            None,
                        )
                    })?;
                path.sources.insert(target);
                path.previous_sources.insert(target);
                hold
            };
            path.expr = global_arena
                .alloc(celox_slt::SLTNode::Mux {
                    cond: ready_cond,
                    then_expr: path.expr,
                    else_expr,
                })
                .map_err(|error| {
                    ParserError::illegal_context("startup readiness gate", error.to_string(), None)
                })?;
            path.sources.insert(ready_atom);
            path.transparent_copy = false;
            *gated_startup = true;
        }
    }
    for path in &mut relocated_module.comb_blocks {
        if let celox_slt::LogicPathTarget::Process {
            unit,
            after_initials,
            ..
        } = &mut path.target
        {
            if let Some(ready) = startup_ready.filter(|_| *after_initials)
                && !startup_statuses.is_empty()
            {
                path.sources.insert(VarAtomBase::new(ready, 0, 0));
            }
            **unit = relocate_executation_unit_with_errors(
                unit,
                &|addr| *addr,
                runtime_error_codes,
                runtime_event_site_map,
                extern_function_map,
                function_base,
            );
            if let Some(ready) = startup_ready.filter(|_| *after_initials)
                && !startup_statuses.is_empty()
            {
                **unit = after_initial_processes(unit, ready);
                *gated_startup = true;
            }
        }
    }
    merge_same_process_targets(&mut relocated_module.comb_blocks, global_arena)?;
    exclude_written_process_sensitivity(&mut relocated_module.comb_blocks);
    comb_blocks.extend(relocated_module.comb_blocks);
    comb_observers.extend(relocated_module.comb_observers);
    Ok(())
}

/// Merge overlapping or adjacent `LogicPathTarget::Process` entries emitted by
/// the same combinational process that relocate to the same `AbsoluteAddr`, as
/// happens when multiple `ref` ports of one instance alias the same parent
/// variable.
fn merge_same_process_targets(
    comb_blocks: &mut Vec<celox_slt::LogicPath<AbsoluteAddr>>,
    global_arena: &mut SLTNodeArena<AbsoluteAddr>,
) -> Result<(), ParserError> {
    let mut groups: HashMap<(AbsoluteAddr, AbsoluteAddr), Vec<usize>> = HashMap::default();
    for (idx, path) in comb_blocks.iter().enumerate() {
        if let celox_slt::LogicPathTarget::Process {
            process, target, ..
        } = &path.target
        {
            groups.entry((*process, target.id)).or_default().push(idx);
        }
    }
    if !groups.values().any(|indices| indices.len() > 1) {
        return Ok(());
    }
    let mut removed = vec![false; comb_blocks.len()];
    for ((_, target_id), mut indices) in groups {
        if indices.len() <= 1 {
            continue;
        }
        indices.sort_by_key(|&idx| {
            let var = comb_blocks[idx]
                .target
                .var()
                .expect("process target has a var");
            (var.access.lsb, var.access.msb)
        });
        let mut keep_idx: Option<usize> = None;
        for next_idx in indices {
            let next_access = comb_blocks[next_idx]
                .target
                .var()
                .expect("process target has a var")
                .access;
            let Some(k_idx) = keep_idx else {
                keep_idx = Some(next_idx);
                continue;
            };
            let keep_access = comb_blocks[k_idx]
                .target
                .var()
                .expect("process target has a var")
                .access;
            if next_access.lsb.saturating_sub(1) > keep_access.msb {
                keep_idx = Some(next_idx);
                continue;
            }
            let next = comb_blocks[next_idx].clone();
            removed[next_idx] = true;
            let keep = &mut comb_blocks[k_idx];
            keep.sources.extend(next.sources);
            keep.previous_sources.extend(next.previous_sources);
            keep.address_sources.extend(next.address_sources);
            keep.order_before.extend(next.order_before);
            keep.comb_capture_enable_always |= next.comb_capture_enable_always;
            for item in next.local_inputs {
                if !keep.local_inputs.contains(&item) {
                    keep.local_inputs.push(item);
                }
            }
            for site in next.comb_capture_enable_sites {
                if !keep.comb_capture_enable_sites.contains(&site) {
                    keep.comb_capture_enable_sites.push(site);
                }
            }
            for node in next.pre_lower_nodes {
                if !keep.pre_lower_nodes.contains(&node) {
                    keep.pre_lower_nodes.push(node);
                }
            }
            let new_msb = keep_access.msb.max(next_access.msb);
            if new_msb != keep_access.msb
                && let celox_slt::LogicPathTarget::Process { target, .. } = &mut keep.target
            {
                target.access.msb = new_msb;
                let updated_access = target.access;
                keep.expr = global_arena
                    .alloc(celox_slt::SLTNode::Input {
                        variable: target_id,
                        signed: false,
                        index: Vec::new(),
                        access: updated_access,
                    })
                    .map_err(|error| {
                        ParserError::illegal_context(
                            "comb process target merge",
                            error.to_string(),
                            None,
                        )
                    })?;
            }
        }
    }
    let mut idx = 0usize;
    comb_blocks.retain(|_| {
        let keep = !removed[idx];
        idx += 1;
        keep
    });
    Ok(())
}

fn subtract_written_ranges(
    atom: VarAtomBase<AbsoluteAddr>,
    written: &[VarAtomBase<AbsoluteAddr>],
) -> Vec<(usize, usize)> {
    let mut ranges = vec![(atom.access.lsb, atom.access.msb)];
    for target in written.iter().filter(|target| target.id == atom.id) {
        ranges = ranges
            .into_iter()
            .flat_map(|(lsb, msb)| {
                if target.access.msb < lsb || target.access.lsb > msb {
                    return vec![(lsb, msb)];
                }
                let mut kept = Vec::new();
                if lsb < target.access.lsb {
                    kept.push((lsb, target.access.lsb - 1));
                }
                if target.access.msb < msb {
                    kept.push((target.access.msb + 1, msb));
                }
                kept
            })
            .collect();
    }
    ranges
}

/// Exclude storage written by a combinational process from its own relocated
/// sources, sensitivity counters, and activation guard snapshots.
///
/// Frontends subtract written formals before elaboration, which misses sibling
/// `ref` ports (or package/hierarchical aliases) that relocate to the same
/// physical variable in a given instance.
pub(super) fn exclude_written_process_sensitivity(
    comb_blocks: &mut [celox_slt::LogicPath<AbsoluteAddr>],
) {
    let mut groups: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
    for (idx, path) in comb_blocks.iter().enumerate() {
        if let celox_slt::LogicPathTarget::Process { process, .. } = &path.target {
            groups.entry(*process).or_default().push(idx);
        }
    }
    for (process_id, indices) in groups {
        let mut written_targets = Vec::new();
        for &idx in &indices {
            if let celox_slt::LogicPathTarget::Process { target, .. } = &comb_blocks[idx].target
                && target.id != process_id
            {
                written_targets.push(*target);
            }
        }
        if written_targets.is_empty() {
            continue;
        }
        for &idx in &indices {
            let path = &mut comb_blocks[idx];
            if path.sources.iter().any(|source| {
                written_targets
                    .iter()
                    .any(|target| target.id == source.id && target.access.overlaps(&source.access))
            }) {
                let old_sources = std::mem::take(&mut path.sources);
                for source in old_sources {
                    for (lsb, msb) in subtract_written_ranges(source, &written_targets) {
                        path.sources.insert(VarAtomBase::new(source.id, lsb, msb));
                    }
                }
            }
        }
        let guard_updates: HashMap<AbsoluteAddr, (VarAtomBase<AbsoluteAddr>, Vec<(usize, usize)>)> = {
            let celox_slt::LogicPathTarget::Process {
                written_excluded_inputs,
                ..
            } = &comb_blocks[indices[0]].target
            else {
                unreachable!()
            };
            written_excluded_inputs
                .iter()
                .filter(|&&(source, _)| {
                    written_targets.iter().any(|target| {
                        target.id == source.id && target.access.overlaps(&source.access)
                    })
                })
                .map(|&(source, saved)| {
                    (
                        saved,
                        (source, subtract_written_ranges(source, &written_targets)),
                    )
                })
                .collect()
        };
        if guard_updates.is_empty() {
            continue;
        }
        let rewritten_unit = {
            let celox_slt::LogicPathTarget::Process { unit, .. } =
                &mut comb_blocks[indices[0]].target
            else {
                unreachable!()
            };
            narrow_comb_process_guard(unit, &guard_updates);
            unit.clone()
        };
        for &idx in &indices {
            let celox_slt::LogicPathTarget::Process {
                sensitivity_counters,
                written_excluded_inputs,
                unit,
                ..
            } = &mut comb_blocks[idx].target
            else {
                unreachable!()
            };
            if idx != indices[0] {
                *unit = rewritten_unit.clone();
            }
            let old_counters = std::mem::take(sensitivity_counters);
            for (source, counter) in old_counters {
                for (lsb, msb) in subtract_written_ranges(source, &written_targets) {
                    sensitivity_counters.push((VarAtomBase::new(source.id, lsb, msb), counter));
                }
            }
            let old_inputs = std::mem::take(written_excluded_inputs);
            for (source, saved) in old_inputs {
                for (lsb, msb) in subtract_written_ranges(source, &written_targets) {
                    written_excluded_inputs.push((VarAtomBase::new(source.id, lsb, msb), saved));
                }
            }
        }
    }
}

fn narrow_comb_process_guard(
    unit: &mut ExecutionUnit<AbsoluteAddr>,
    guard_updates: &HashMap<AbsoluteAddr, (VarAtomBase<AbsoluteAddr>, Vec<(usize, usize)>)>,
) {
    use celox_sir::{BinaryOp, RegisterId, RegisterType, SIRValue};

    let mut saved_loads: HashMap<RegisterId, (VarAtomBase<AbsoluteAddr>, Vec<(usize, usize)>)> =
        HashMap::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Load(dst, addr, ..) = inst
                && let Some(update) = guard_updates.get(addr)
            {
                saved_loads.insert(*dst, update.clone());
            }
        }
    }

    let mut next_reg = unit
        .register_map
        .keys()
        .map(|reg| reg.0 + 1)
        .max()
        .unwrap_or(0);
    let mut alloc_reg = |register_map: &mut HashMap<RegisterId, RegisterType>, ty: RegisterType| {
        let reg = RegisterId(next_reg);
        next_reg += 1;
        register_map.insert(reg, ty);
        reg
    };
    let mut dropped_source_regs = HashSet::default();
    let mut block_ids: Vec<_> = unit.blocks.keys().copied().collect();
    block_ids.sort_unstable();
    for block_id in block_ids {
        let block = unit
            .blocks
            .get_mut(&block_id)
            .expect("block id collected from unit");
        let old_insts = std::mem::take(&mut block.instructions);
        let mut new_insts = Vec::with_capacity(old_insts.len());
        for inst in old_insts {
            match inst {
                SIRInstruction::Load(_, addr, ..)
                    if guard_updates
                        .get(&addr)
                        .is_some_and(|(_, kept)| kept.is_empty()) => {}
                SIRInstruction::Store(addr, _, _, src_reg, ..)
                    if guard_updates
                        .get(&addr)
                        .is_some_and(|(_, kept)| kept.is_empty()) =>
                {
                    dropped_source_regs.insert(src_reg);
                }
                SIRInstruction::Binary(differs, lhs, BinaryOp::NeCase, rhs)
                    if saved_loads.contains_key(&rhs) || saved_loads.contains_key(&lhs) =>
                {
                    let (current, previous, (orig_source, kept)) =
                        if let Some(entry) = saved_loads.get(&rhs) {
                            (lhs, rhs, entry)
                        } else {
                            (rhs, lhs, &saved_loads[&lhs])
                        };
                    if kept.is_empty() {
                        dropped_source_regs.insert(current);
                        new_insts.push(SIRInstruction::Imm(differs, SIRValue::new(0u8)));
                    } else {
                        let cur_is_logic = matches!(
                            unit.register_map.get(&current),
                            Some(RegisterType::Logic { .. })
                        );
                        let prev_is_logic = matches!(
                            unit.register_map.get(&previous),
                            Some(RegisterType::Logic { .. })
                        );
                        let part_ty = |is_logic: bool, sub_w: usize| {
                            if is_logic {
                                RegisterType::Logic { width: sub_w }
                            } else {
                                RegisterType::Bit {
                                    width: sub_w,
                                    signed: false,
                                }
                            }
                        };
                        let mut acc: Option<RegisterId> = None;
                        for (idx, &(k_lsb, k_msb)) in kept.iter().enumerate() {
                            let sub_w = k_msb - k_lsb + 1;
                            let cur_part =
                                alloc_reg(&mut unit.register_map, part_ty(cur_is_logic, sub_w));
                            let prev_part =
                                alloc_reg(&mut unit.register_map, part_ty(prev_is_logic, sub_w));
                            let rel_lsb = k_lsb - orig_source.access.lsb;
                            new_insts
                                .push(SIRInstruction::Slice(cur_part, current, rel_lsb, sub_w));
                            new_insts
                                .push(SIRInstruction::Slice(prev_part, previous, rel_lsb, sub_w));
                            let is_last = idx + 1 == kept.len();
                            match acc {
                                None if is_last => {
                                    new_insts.push(SIRInstruction::Binary(
                                        differs,
                                        cur_part,
                                        BinaryOp::NeCase,
                                        prev_part,
                                    ));
                                }
                                None => {
                                    let part_diff = alloc_reg(
                                        &mut unit.register_map,
                                        RegisterType::Bit {
                                            width: 1,
                                            signed: false,
                                        },
                                    );
                                    new_insts.push(SIRInstruction::Binary(
                                        part_diff,
                                        cur_part,
                                        BinaryOp::NeCase,
                                        prev_part,
                                    ));
                                    acc = Some(part_diff);
                                }
                                Some(prev_acc) => {
                                    let part_diff = alloc_reg(
                                        &mut unit.register_map,
                                        RegisterType::Bit {
                                            width: 1,
                                            signed: false,
                                        },
                                    );
                                    new_insts.push(SIRInstruction::Binary(
                                        part_diff,
                                        cur_part,
                                        BinaryOp::NeCase,
                                        prev_part,
                                    ));
                                    let dst = if is_last {
                                        differs
                                    } else {
                                        alloc_reg(
                                            &mut unit.register_map,
                                            RegisterType::Bit {
                                                width: 1,
                                                signed: false,
                                            },
                                        )
                                    };
                                    new_insts.push(SIRInstruction::Binary(
                                        dst,
                                        prev_acc,
                                        BinaryOp::Or,
                                        part_diff,
                                    ));
                                    acc = Some(dst);
                                }
                            }
                        }
                    }
                }
                other => new_insts.push(other),
            }
        }
        block.instructions = new_insts;
    }

    if !dropped_source_regs.is_empty() {
        let mut used_regs = HashSet::default();
        let mark_offset = |used: &mut HashSet<RegisterId>, offset: &SIROffset| {
            for reg in offset.dynamic_registers().into_iter().flatten() {
                used.insert(reg);
            }
        };
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Imm(..) => {}
                    SIRInstruction::Binary(_, lhs, _, rhs) => {
                        used_regs.insert(*lhs);
                        used_regs.insert(*rhs);
                    }
                    SIRInstruction::Unary(_, _, src) | SIRInstruction::Slice(_, src, ..) => {
                        used_regs.insert(*src);
                    }
                    SIRInstruction::Load(_, _, offset, _)
                    | SIRInstruction::Commit(_, _, offset, _, _) => {
                        mark_offset(&mut used_regs, offset);
                    }
                    SIRInstruction::Store(_, offset, _, src, _, _) => {
                        mark_offset(&mut used_regs, offset);
                        used_regs.insert(*src);
                    }
                    SIRInstruction::Concat(_, srcs)
                    | SIRInstruction::RuntimeEvent { args: srcs, .. }
                    | SIRInstruction::CombCaptureEvent { args: srcs, .. }
                    | SIRInstruction::ExternCall { args: srcs, .. } => {
                        used_regs.extend(srcs.iter().copied());
                    }
                    SIRInstruction::Mux(_, cond, then_val, else_val) => {
                        used_regs.insert(*cond);
                        used_regs.insert(*then_val);
                        used_regs.insert(*else_val);
                    }
                    SIRInstruction::CombCaptureEnableIfChanged { old, new, .. } => {
                        used_regs.insert(*old);
                        used_regs.insert(*new);
                    }
                    SIRInstruction::Call { frame, args, .. } => {
                        used_regs.insert(*frame);
                        used_regs.extend(args.iter().map(|(_, reg)| *reg));
                    }
                }
            }
            match &block.terminator {
                SIRTerminator::Jump(_, args) => {
                    used_regs.extend(args.iter().copied());
                }
                SIRTerminator::Branch {
                    cond,
                    true_block,
                    false_block,
                } => {
                    used_regs.insert(*cond);
                    used_regs.extend(true_block.1.iter().copied());
                    used_regs.extend(false_block.1.iter().copied());
                }
                SIRTerminator::Switch { selector, .. } => {
                    used_regs.insert(*selector);
                }
                SIRTerminator::Return | SIRTerminator::Error(_) => {}
            }
        }
        for block in unit.blocks.values_mut() {
            block.instructions.retain(|inst| match inst {
                SIRInstruction::Load(dst, ..) => {
                    !(dropped_source_regs.contains(dst) && !used_regs.contains(dst))
                }
                _ => true,
            });
        }
    }
}

/// Relocate the flip-flop units of the instance that evaluate, with or
/// without applying, under the canonical event of every trigger.
fn relocate_event_evaluations(
    instance: &InstanceRelocation<'_>,
    evaluations: &mut EventEvaluations,
    arena: &mut SLTNodeArena<AbsoluteAddr>,
) -> Result<(), ParserError> {
    let &InstanceRelocation {
        id,
        sim_module,
        bindings,
        clock_domains,
        function_base,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    let relocate = |unit: &ExecutionUnit<RegionedVarAddr>| {
        relocate_executation_unit_with_errors(
            unit,
            &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
            runtime_error_codes,
            runtime_event_site_map,
            extern_function_map,
            function_base,
        )
    };
    let canonical = |signal| {
        let address = bindings.locate(*id, signal);
        clock_domains.get(&address).copied().unwrap_or(address)
    };
    let mut record = |trigger: &celox_design::TriggerSet<SourceVarId>, plan: Vec<_>| {
        for reset in &trigger.resets {
            evaluations
                .entry(canonical(*reset))
                .or_default()
                .extend(plan.iter().cloned());
        }
        evaluations
            .entry(canonical(trigger.clock))
            .or_default()
            .extend(plan);
    };
    for (trigger, batches) in &sim_module.next_state.evaluations {
        let plan = batches
            .iter()
            .map(|batch| match batch {
                EdgeEvaluation::Graph(form) => form
                    .relocate(&sim_module.arena, arena, &|var| bindings.locate(*id, *var))
                    .map(EdgeEvaluation::Graph)
                    .map_err(|e| {
                        ParserError::illegal_context("clock evaluation", e.to_string(), None)
                    }),
                EdgeEvaluation::Procedure(unit) => Ok(EdgeEvaluation::Procedure(relocate(unit))),
            })
            .collect::<Result<Vec<_>, _>>()?;
        record(trigger, plan);
    }
    for (trigger, body) in &sim_module.event_bodies {
        let Some(unit) = &body.sample else { continue };
        if sim_module.next_state.evaluations.contains_key(trigger) {
            continue;
        }
        record(trigger, vec![EdgeEvaluation::Procedure(relocate(unit))]);
    }
    Ok(())
}

/// Non-halting display/report runtime events format register operands and
/// never read or write `WORKING_REGION` or halt control flow, so pure graph
/// samples can safely delay past them.
pub(super) fn blocks_sample_delay(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
    runtime_event_sites: &[celox_design::RuntimeEventSite],
) -> bool {
    if inst.may_fail() {
        return true;
    }
    if !inst.is_host_interaction() {
        return false;
    }
    match inst {
        SIRInstruction::RuntimeEvent { site_id, .. } => !runtime_event_sites
            .get(*site_id as usize)
            .is_some_and(|site| {
                matches!(
                    site.kind,
                    celox_design::RuntimeEventKind::Display
                        | celox_design::RuntimeEventKind::Write
                        | celox_design::RuntimeEventKind::Report(
                            celox_design::Severity::Info
                                | celox_design::Severity::Warning
                                | celox_design::Severity::Error
                        )
                )
            }),
        _ => true,
    }
}

/// Graphs can share a sampling pass across a procedure when delaying their
/// staging until after the procedure preserves every read and write.
fn can_delay_samples(
    procedure: &ExecutionUnit<RegionedAbsoluteAddr>,
    reads: &HashSet<RegionedAbsoluteAddr>,
    writes: &HashSet<RegionedAbsoluteAddr>,
    runtime_event_sites: &[celox_design::RuntimeEventSite],
) -> bool {
    procedure.blocks.values().all(|block| {
        !matches!(block.terminator, SIRTerminator::Error(_))
            && block.instructions.iter().all(|inst| {
                !blocks_sample_delay(inst, runtime_event_sites)
                    && inst.state_writes().objects().is_some_and(|mut addresses| {
                        addresses.all(|addr| !reads.contains(addr) && !writes.contains(addr))
                    })
                    && inst
                        .state_reads()
                        .objects()
                        .is_some_and(|mut addresses| addresses.all(|addr| !writes.contains(addr)))
            })
    })
}

/// Separate the destinations whose operands a procedure changes or whose
/// staging slots it touches. All ports of one array travel together in their
/// original order, since two dynamic indices may denote the same word.
fn take_conflicting_samples(
    form: &mut NextStateForm<AbsoluteAddr>,
    arena: &SLTNodeArena<AbsoluteAddr>,
    procedure: &ExecutionUnit<RegionedAbsoluteAddr>,
    movable: bool,
    runtime_event_sites: &[celox_design::RuntimeEventSite],
) -> NextStateForm<AbsoluteAddr> {
    let mut changed = HashSet::default();
    let mut touched = HashSet::default();
    for block in procedure.blocks.values() {
        if !movable || matches!(block.terminator, SIRTerminator::Error(_)) {
            return std::mem::take(form);
        }
        for inst in &block.instructions {
            if blocks_sample_delay(inst, runtime_event_sites) {
                return std::mem::take(form);
            }
            let (Some(reads), Some(writes)) =
                (inst.state_reads().objects(), inst.state_writes().objects())
            else {
                return std::mem::take(form);
            };
            touched.extend(reads.copied());
            for addr in writes {
                touched.insert(*addr);
                if addr.region == STABLE_REGION {
                    changed.insert(addr.absolute_addr());
                }
            }
        }
    }
    let mut early = HashSet::default();
    let mut check = |target, region, nodes: &[NodeId]| {
        let slot = RegionedAbsoluteAddr::from_absolute_addr(region, target);
        let reads_changed = |node| match arena.get(node) {
            celox_slt::SLTNode::Input { variable, .. } => changed.contains(variable),
            _ => false,
        };
        if touched.contains(&slot)
            || (!changed.is_empty()
                && celox_slt::canon::reachable(arena, nodes.iter().copied())
                    .into_iter()
                    .any(reads_changed))
        {
            early.insert(target);
        }
    };
    for r in &form.roots {
        if let Some(enable) = &r.enable {
            check(
                r.target,
                WORKING_REGION,
                &[r.value, enable.condition, enable.data],
            );
        } else {
            check(r.target, WORKING_REGION, &[r.value]);
        }
    }
    for p in &form.ports {
        check(
            p.array,
            celox_design::SPARSE_WORKING_REGION,
            &[p.guard, p.index, p.value],
        );
    }
    let early_banks: HashSet<_> = form
        .roots
        .iter()
        .filter(|r| early.contains(&r.target))
        .filter_map(|r| r.enable.as_ref().map(|e| e.slot))
        .collect();
    early.extend(
        form.roots
            .iter()
            .filter(|r| {
                r.enable
                    .as_ref()
                    .is_some_and(|e| early_banks.contains(&e.slot))
            })
            .map(|r| r.target),
    );
    let (roots, late) = std::mem::take(&mut form.roots)
        .into_iter()
        .partition(|r| early.contains(&r.target));
    form.roots = late;
    let (ports, late) = std::mem::take(&mut form.ports)
        .into_iter()
        .partition(|p| early.contains(&p.array));
    form.ports = late;
    NextStateForm { roots, ports }
}

/// Coalesce symbolic samples across instances until a procedure needs a staged
/// write or may invalidate a sampled input. Publication keeps its original order.
pub(super) fn lower_event_evaluations(
    events: EventEvaluations,
    arena: &SLTNodeArena<AbsoluteAddr>,
    elements: &HashMap<AbsoluteAddr, usize>,
    updates: &mut ScheduledUpdates,
    direct_events: &HashSet<AbsoluteAddr>,
    runtime_event_sites: &[celox_design::RuntimeEventSite],
    four_state: bool,
) -> Result<(), ParserError> {
    let lower = |form: &NextStateForm<_>, publication| {
        lower_transition(
            arena,
            form,
            publication,
            four_state,
            |addr, region| RegionedAbsoluteAddr::from_absolute_addr(region, addr),
            elements,
        )
        .map_err(|e| ParserError::illegal_context("clock evaluation", e, None))
    };
    for (event, evaluations) in events {
        let update = updates.events.entry(event).or_default();
        let mut units = Vec::new();
        let mut pending = NextStateForm::default();
        let mut reads = HashSet::default();
        let mut writes = HashSet::default();
        let mut roots = 0;
        let mut ports = 0;
        let mut procedures = 0;
        let mixed = evaluations
            .iter()
            .any(|e| matches!(e, EdgeEvaluation::Procedure(_)));
        let mut movable = true;
        for evaluation in evaluations {
            match evaluation {
                EdgeEvaluation::Graph(form) => {
                    if mixed {
                        for node in celox_slt::canon::reachable(arena, form.nodes()) {
                            use celox_slt::SLTNode;
                            match arena.get(node) {
                                SLTNode::Input { variable, .. } => {
                                    reads.insert(RegionedAbsoluteAddr::from_absolute_addr(
                                        STABLE_REGION,
                                        *variable,
                                    ));
                                }
                                SLTNode::ForFold { .. }
                                | SLTNode::ForFoldGroup { .. }
                                | SLTNode::Capture { .. } => movable = false,
                                SLTNode::Constant(..)
                                | SLTNode::Binary(..)
                                | SLTNode::Unary(..)
                                | SLTNode::Mux { .. }
                                | SLTNode::Concat(..)
                                | SLTNode::Slice { .. } => {}
                            }
                        }
                        writes.extend(form.roots.iter().map(|root| {
                            RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, root.target)
                        }));
                        writes.extend(form.ports.iter().map(|port| {
                            RegionedAbsoluteAddr::from_absolute_addr(
                                celox_design::SPARSE_WORKING_REGION,
                                port.array,
                            )
                        }));
                    }
                    roots += form.roots.len();
                    ports += form.ports.len();
                    pending.roots.extend(form.roots);
                    pending.ports.extend(form.ports);
                }
                EdgeEvaluation::Procedure(unit) => {
                    if !writes.is_empty()
                        && (!movable
                            || !can_delay_samples(&unit, &reads, &writes, runtime_event_sites))
                    {
                        let early = take_conflicting_samples(
                            &mut pending,
                            arena,
                            &unit,
                            movable,
                            runtime_event_sites,
                        );
                        if !early.roots.is_empty() || !early.ports.is_empty() {
                            units.push(lower(&early, Publication::Deferred)?);
                        }
                        // The fast disjointness check may retain a superset
                        // until the last pending destination has been emitted.
                        if pending.roots.is_empty() && pending.ports.is_empty() {
                            reads.clear();
                            writes.clear();
                            movable = true;
                        }
                    }
                    procedures += 1;
                    units.push(unit);
                }
            }
        }
        let mut direct_unit = None;
        if !pending.roots.is_empty() || !pending.ports.is_empty() {
            if direct_events.contains(&event) {
                direct_unit = Some(lower(&pending, Publication::Direct)?);
            } else if !four_state
                && let Some(applications) = update.entry(UpdateEntry::Publish)
                && let Some(direct) =
                    sampled::combined(arena, &pending, elements, &units, applications)?
            {
                direct_unit = Some(direct);
            }
            units.push(lower(&pending, Publication::Deferred)?);
        }
        if let Some(direct) = direct_unit {
            update.set(UpdateEntry::Transition, vec![direct]);
        } else {
            let publications = update.entry(UpdateEntry::Publish).ok_or_else(|| {
                ParserError::illegal_context(
                    "event assembly",
                    "event has no publication phase",
                    None,
                )
            })?;
            // An unconditional error or nonreturning procedure ends the event.
            // Only returning samples can reach a later sample or publication.
            let mut phases = Vec::new();
            for unit in units.iter().chain(publications) {
                phases.push(unit);
                if !unit
                    .blocks
                    .values()
                    .any(|b| matches!(b.terminator, celox_sir::SIRTerminator::Return))
                {
                    break;
                }
            }
            update.set(
                UpdateEntry::Transition,
                vec![celox_sir::merge_sir_eu_refs(&phases).0],
            );
        }
        tracing::debug!(target: "celox::edge_graph", ?event, roots, ports, procedures, graphs = units.len()-procedures, "scheduled edge evaluations");
        update.set(UpdateEntry::Sample, units);
    }
    Ok(())
}

/// Relocate the process kernels of the instance, keyed by the instance and
/// their index in its module.
fn relocate_processes(
    instance: &InstanceRelocation<'_>,
    rebase: &impl Fn(&[celox_design::CallResume]) -> Vec<celox_design::CallResume>,
    processes: &mut Vec<((InstanceId, usize), RelocatedProcess)>,
) {
    let &InstanceRelocation {
        id,
        sim_module,
        bindings,
        function_base,
        ref scope,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    for (index, process) in sim_module.processes.iter().enumerate() {
        processes.push((
            (*id, index),
            RelocatedProcess {
                kernel: relocate_executation_unit_with_errors(
                    &process.kernel,
                    &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
                    runtime_error_codes,
                    runtime_event_site_map,
                    extern_function_map,
                    function_base,
                ),
                slots: process.slots.map(|var_id| bindings.locate(*id, var_id)),
                frame: process
                    .frame
                    .clone()
                    .map(|frame| frame.map(|var_id| bindings.locate(*id, var_id))),
                origin: celox_design::ProcessOrigin {
                    scope: Some(scope.clone()),
                    ..process.origin.clone()
                },
                call_resumes: rebase(&process.call_resumes),
                key: (*id, index),
            },
        ));
    }
}

/// Relocate the flip-flop units of the instance that apply, and their
/// split commits, under the canonical event of every trigger.
fn relocate_publications(
    instance: &InstanceRelocation<'_>,
    split_commits: &mut SplitCommits,
    updates: &mut ScheduledUpdates,
) {
    let &InstanceRelocation {
        id,
        sim_module,
        bindings,
        clock_domains,
        function_base,
        ref runtime_error_codes,
        ref runtime_event_site_map,
        ref extern_function_map,
        ..
    } = instance;
    for (trigger_set, body) in &sim_module.event_bodies {
        let eu = &body.publish;
        let clock_addr = bindings.locate(*id, trigger_set.clock);
        let canonical_addr = clock_domains
            .get(&clock_addr)
            .copied()
            .unwrap_or(clock_addr);
        // The split commit of each apply unit, in the same order.
        let split = sim_module
            .split_commit_ff_blocks
            .get(trigger_set)
            .map(|split| SplitCommit {
                active: relocate_executation_unit_with_errors(
                    &split.active,
                    &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
                    runtime_error_codes,
                    runtime_event_site_map,
                    extern_function_map,
                    function_base,
                ),
                nba: relocate_executation_unit_with_errors(
                    &split.nba,
                    &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
                    runtime_error_codes,
                    runtime_event_site_map,
                    extern_function_map,
                    function_base,
                ),
            });
        // Pushed like the apply units below: the clock, then each reset.
        split_commits
            .entry(canonical_addr)
            .or_default()
            .push(split.clone());
        for &reset in &trigger_set.resets {
            let reset_addr = bindings.locate(*id, reset);
            let canonical_addr = clock_domains
                .get(&reset_addr)
                .copied()
                .unwrap_or(reset_addr);
            split_commits
                .entry(canonical_addr)
                .or_default()
                .push(split.clone());
        }
        updates
            .events
            .entry(canonical_addr)
            .or_default()
            .entry_or_default(UpdateEntry::Publish)
            .push(relocate_executation_unit_with_errors(
                eu,
                &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
                runtime_error_codes,
                runtime_event_site_map,
                extern_function_map,
                function_base,
            ));

        for &reset in &trigger_set.resets {
            let reset_addr = bindings.locate(*id, reset);
            let canonical_addr = clock_domains
                .get(&reset_addr)
                .copied()
                .unwrap_or(reset_addr);
            updates
                .events
                .entry(canonical_addr)
                .or_default()
                .entry_or_default(UpdateEntry::Publish)
                .push(relocate_executation_unit_with_errors(
                    eu,
                    &|addr| bindings.locate_regioned(addr.region, *id, addr.var_id),
                    runtime_error_codes,
                    runtime_event_site_map,
                    extern_function_map,
                    function_base,
                ));
        }
    }
}

/// A process kernel placed in one instance.
pub(super) struct RelocatedProcess {
    pub(super) kernel: ExecutionUnit<RegionedAbsoluteAddr>,
    pub(super) slots: ProcessSlots<AbsoluteAddr>,
    pub(super) frame: Option<celox_design::ProcessFrame<AbsoluteAddr>>,
    pub(super) origin: celox_design::ProcessOrigin,
    /// The calls at which the kernel can be suspended inside the callee.
    pub(super) call_resumes: Vec<celox_design::CallResume>,
    /// The instance and the module-local index of the process.
    pub(super) key: (InstanceId, usize),
}
