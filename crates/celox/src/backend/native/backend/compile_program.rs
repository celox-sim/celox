//! Compiling a whole program to native code.

use super::*;

pub(super) const NATIVE_REGIONS: bool = cfg!(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
));

pub(super) fn kernel_call(slot: usize, internal: bool) -> Result<u32, SimulatorError> {
    let slot = u32::try_from(slot)
        .ok()
        .filter(|&slot| slot < crate::scheduler::CALLEE_PLACEHOLDER)
        .ok_or_else(|| codegen_message("too many native extern functions"))?;
    let tag = if internal && NATIVE_REGIONS {
        celox_sir::extern_abi::NATIVE_REGION_CALL_TAG
    } else {
        celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG
    };
    Ok(tag | slot)
}

pub(super) fn compile_program(
    laid_out: &LaidOutProgram,
    options: &SimulatorOptions,
    capture_trace: bool,
    cancel: Option<&CompileCancel>,
) -> Result<(NativeProgramImage, Option<NativeCodegenTrace>), SimulatorError> {
    compile_program_with_outlining_threshold(
        laid_out,
        options,
        capture_trace,
        cancel,
        32_768,
        false,
        UNIT_SPLIT_INSTRUCTIONS,
    )
}

/// [`compile_program`] without the function units: their kernel offsets are
/// [`LAZY_FUNCTION_OFFSET`], for [`LazyFunctions`] to compile each at its
/// first call. The image can only be loaded with them.
#[cfg(lazy_native_functions)]
pub(super) fn compile_program_without_functions(
    laid_out: &LaidOutProgram,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
) -> Result<NativeProgramImage, SimulatorError> {
    let (image, trace) = compile_program_with_outlining_threshold(
        laid_out,
        options,
        false,
        cancel,
        32_768,
        true,
        UNIT_SPLIT_INSTRUCTIONS,
    )?;
    debug_assert!(trace.is_none());
    Ok(image)
}

/// The options every unit of a program with function units compiles with:
/// `options` with the units' frames. `None` for a program without them,
/// which compiles with the options it was given.
pub(super) fn function_options(
    sir: &LaidOutProgram,
    options: &SimulatorOptions,
) -> Result<Option<SimulatorOptions>, SimulatorError> {
    if sir.sir.functions.is_empty() {
        return Ok(None);
    }
    let extern_count = sir.runtime().runtime_schema.extern_functions.len();
    let mut with_functions = options.clone();
    with_functions.x86_options.functions =
        Some(std::sync::Arc::new(crate::backend::NativeFunctions {
            frames: sir
                .sir
                .functions
                .iter()
                .map(|function| function.frame.clone())
                .collect(),
            first_slot: u32::try_from(extern_count)
                .map_err(|_| codegen_message("too many native extern functions"))?,
        }));
    Ok(Some(with_functions))
}

/// Match each scheduler callee to the first equivalent settle unit. The
/// scheduler may omit typed shadows after a wide store. Stripping them
/// preserves the entry, blocks and registers, so only compare candidates
/// with those same properties. Always check full equality before sharing
/// code. Keep at most one stripped copy alive, even for a split settle.
fn settle_callee_slots(
    observe: &[ExecutionUnit<RegionedAbsoluteAddr>],
    callees: &[ExecutionUnit<RegionedAbsoluteAddr>],
    split: bool,
    allow_merged: bool,
) -> Vec<Option<usize>> {
    let mut slots = vec![None; callees.len()];
    if callees.is_empty() || observe.is_empty() {
        return slots;
    }
    if !split && observe.len() != 1 {
        if !allow_merged {
            return slots;
        }
        let refs: Vec<_> = observe.iter().collect();
        let (merged, _) = celox_sir::merge_sir_eu_refs(&refs);
        let stripped = crate::settle::without_shadow_commits(&merged);
        for (i, callee) in callees.iter().enumerate() {
            if *callee == merged || *callee == *stripped {
                slots[i] = Some(0);
            }
        }
        return slots;
    }
    let shape = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        (
            unit.entry_block_id,
            unit.blocks.len(),
            unit.register_map.len(),
        )
    };
    let mut candidates: HashMap<_, Vec<usize>> = observe
        .iter()
        .map(|unit| (shape(unit), Vec::new()))
        .collect();
    for (i, callee) in callees.iter().enumerate() {
        if let Some(indices) = candidates.get_mut(&shape(callee)) {
            indices.push(i);
        }
    }
    for (chunk, unit) in observe.iter().enumerate() {
        // Slot zero calls the complete settle. Chunks start at one.
        let slot = if observe.len() == 1 { 0 } else { chunk + 1 };
        let mut stripped = None;
        candidates.get_mut(&shape(unit)).unwrap().retain(|&i| {
            let callee = &callees[i];
            if unit == callee
                || stripped
                    .get_or_insert_with(|| crate::settle::without_shadow_commits(unit))
                    .as_ref()
                    == callee
            {
                slots[i] = Some(slot);
                return false;
            }
            true
        });
    }
    slots
}

/// Match scheduler callees that represent an event's `Transition`
/// (`eval_apply_ff`), `Sample` (`eval_only_ff`), or `Publish` (`apply_ff`)
/// directly to that event's compiled FF task, avoiding compiling and emitting
/// a second copy of the same machine code (and enabling parallel lane
/// dispatch for `Transition` tasks when parallel lanes are active).
fn event_callee_slots(
    sir: &LaidOutProgram,
    task_bindings: &NativeTaskBindings,
    settle_callees: &[Option<usize>],
    speculative_callees: bool,
    capture_trace: bool,
) -> (Vec<Option<usize>>, Vec<usize>) {
    let callees = &sir.scheduler_callees;
    let mut slots = vec![None; callees.len()];
    let mut task_ids: Vec<usize> = Vec::new();
    if callees.is_empty() || sir.sir.updates.events.is_empty() {
        return (slots, task_ids);
    }
    let mut called_by_callee = vec![false; callees.len()];
    for (i, unit) in callees.iter().enumerate() {
        if settle_callees[i].is_some() {
            continue;
        }
        for target in scheduler_callees_called(unit, crate::scheduler::CALLEE_PLACEHOLDER) {
            if let Some(flag) = called_by_callee.get_mut(target) {
                *flag = true;
            }
        }
    }
    let shape = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        (
            unit.entry_block_id,
            unit.blocks.len(),
            unit.register_map.len(),
        )
    };
    let mut candidates: HashMap<_, Vec<usize>> = HashMap::default();
    for (i, callee) in callees.iter().enumerate() {
        if settle_callees[i].is_none() && !called_by_callee[i] {
            candidates.entry(shape(callee)).or_default().push(i);
        }
    }
    if candidates.is_empty() {
        return (slots, task_ids);
    }
    // Under speculative 2-state specialization, keep non-Transition callees as
    // independent `SchedulerCallee` dispatch targets; otherwise share every
    // event entry (`Transition`, `Sample`, `Publish`).
    let entries: &[(celox_sir::UpdateEntry, &str)] = if speculative_callees {
        &[(celox_sir::UpdateEntry::Transition, "eval_apply_ff")]
    } else {
        &[
            (celox_sir::UpdateEntry::Transition, "eval_apply_ff"),
            (celox_sir::UpdateEntry::Sample, "eval_only_ff"),
            (celox_sir::UpdateEntry::Publish, "apply_ff"),
        ]
    };
    let mut events: Vec<_> = if speculative_callees {
        sir.sir
            .parallel
            .as_ref()
            .map(|p| p.events.keys().copied().collect())
            .unwrap_or_default()
    } else {
        sir.sir.updates.events.keys().copied().collect()
    };
    events.sort_unstable();
    let mut seen_tasks = HashSet::default();
    for event in events {
        for &(entry, label) in entries {
            let Some(&task_id) = task_bindings.get(&(label, event)) else {
                continue;
            };
            if !seen_tasks.insert(task_id) {
                continue;
            }
            let Some(units) = sir.sir.updates.at(&event, entry) else {
                continue;
            };
            if units.is_empty() {
                continue;
            }
            let merged_holder;
            let expected: &ExecutionUnit<RegionedAbsoluteAddr> = if units.len() == 1 {
                &units[0]
            } else {
                let refs: Vec<_> = units.iter().collect();
                merged_holder = celox_sir::merge_sir_eu_refs(&refs).0;
                &merged_holder
            };
            let Some(indices) = candidates.get_mut(&shape(expected)) else {
                continue;
            };
            let mut stripped = None;
            indices.retain(|&i| {
                let callee = &callees[i];
                let matches = callee == expected
                    || (!capture_trace
                        && callee
                            == stripped
                                .get_or_insert_with(|| {
                                    crate::settle::without_shadow_commits(expected)
                                })
                                .as_ref());
                if matches {
                    let slot_index = match task_ids.iter().position(|&id| id == task_id) {
                        Some(index) => index,
                        None => {
                            let index = task_ids.len();
                            task_ids.push(task_id);
                            index
                        }
                    };
                    slots[i] = Some(slot_index);
                    return false;
                }
                true
            });
        }
    }
    (slots, task_ids)
}

pub(super) fn compile_program_with_outlining_threshold(
    laid_out: &LaidOutProgram,
    options: &SimulatorOptions,
    capture_trace: bool,
    cancel: Option<&CompileCancel>,
    outline_threshold: usize,
    lazy_functions: bool,
    split_limit: usize,
) -> Result<(NativeProgramImage, Option<NativeCodegenTrace>), SimulatorError> {
    laid_out.reject_unsupported_callee_stores("native", true)?;
    let sir = laid_out;
    let layout = laid_out.layout();
    // Function units take the extern address table slots after the DPI
    // imports, before the generated kernels. Every unit may call them, so
    // every compile sees their frames; a program without them compiles with
    // the options it was given.
    let extern_count = sir.runtime().runtime_schema.extern_functions.len();
    let function_options = function_options(sir, options)?;
    let options = function_options.as_ref().unwrap_or(options);
    let (function_jits, lazy_functions) = if lazy_functions {
        (Vec::new(), sir.sir.functions.len())
    } else {
        (compile_function_units(sir, layout, options, cancel)?, 0)
    };
    let force_bindings =
        build_force_bindings(sir.runtime(), layout, &options.signal_access.force_signals)?;
    let (compile_tasks, task_bindings) = collect_event_compile_tasks(sir);
    let comb_blocks = sir
        .sir
        .updates
        .observe
        .iter()
        .map(|unit| unit.blocks.len())
        .sum::<usize>();
    let size = |units: &[&ExecutionUnit<RegionedAbsoluteAddr>]| {
        (
            units.iter().map(|unit| unit.blocks.len()).sum::<usize>(),
            units
                .iter()
                .flat_map(|unit| unit.blocks.values())
                .map(|block| block.instructions.len())
                .sum::<usize>(),
        )
    };
    let comb_size = size(&sir.sir.updates.observe.iter().collect::<Vec<_>>());
    // Execution units already communicate through state. Keep large units
    // separate instead of rebuilding a single allocator problem, and dispatch
    // them through the same bounded pool as the FF functions.
    let split_comb = cfg!(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )) && !capture_trace
        && sir.sir.updates.observe.len() > 1
        && comb_size.1 >= outline_threshold;
    // The compiled scheduler's callees take the slots after the function
    // units, before the generated kernels. A callee that is a unit of the
    // settle calls the settle's own code instead: the whole settle, or its
    // chunk when the settle compiles in chunks.
    let callee_base = extern_count + sir.sir.functions.len();
    let speculative_callees =
        !capture_trace && super::super::speculative_2s::supports_speculative_2s(sir, options);
    let parallel_lanes_active = options.compile_lane_kernels && sir.sir.parallel.is_some();
    // Online JIT-PGO and offline AOT PGO are disabled when lane kernels or
    // speculative 2-state specialization own dispatch, as well as under
    // baseline emission. Online/generate capture also requires `!capture_trace`.
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let pgo_config = match &options.native_pgo {
        crate::NativePgoMode::Auto => {
            if cfg!(all(target_arch = "x86_64", not(feature = "arm64-codegen")))
                && !capture_trace
                && !options.x86_options.baseline
                && !speculative_callees
                && !parallel_lanes_active
            {
                CompilePgoConfig::OnlineCapture
            } else {
                CompilePgoConfig::Off
            }
        }
        crate::NativePgoMode::Generate => {
            if !capture_trace
                && !options.x86_options.baseline
                && !speculative_callees
                && !parallel_lanes_active
            {
                CompilePgoConfig::AotGenerate
            } else {
                CompilePgoConfig::Off
            }
        }
        crate::NativePgoMode::Use(profile) => {
            if !options.x86_options.baseline && !speculative_callees && !parallel_lanes_active {
                CompilePgoConfig::AotUse {
                    profile: profile.as_ref(),
                    hot_pct: super::super::online_pgo::aot::hot_pct_from_env(),
                    report: super::super::online_pgo::aot::report_enabled_from_env(),
                }
            } else {
                CompilePgoConfig::Off
            }
        }
    };
    #[cfg(not(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )))]
    let pgo_config = {
        let _ = parallel_lanes_active;
        CompilePgoConfig::Off
    };
    let task_names: Vec<String> = {
        let mut label_indices = HashMap::<&str, usize>::default();
        compile_tasks
            .iter()
            .map(|task| {
                let index = label_indices.entry(task.label).or_default();
                let name = format!("{}[{index}]", task.label);
                *index += 1;
                name
            })
            .collect()
    };
    // Single-threaded, non-speculative x86-64 builds never replace comb/event
    // extern table slots with C-ABI trampolines, so kernels called by both the
    // host and the compiled scheduler can expose a lightweight internal region
    // entry behind a host C-ABI trampoline and avoid `wrgsbase`/XMM saves on
    // every scheduler call.
    let dual_entry_kernels =
        NATIVE_REGIONS && !capture_trace && !speculative_callees && sir.sir.parallel.is_none();
    let settle_callees = settle_callee_slots(
        &sir.sir.updates.observe,
        &sir.scheduler_callees,
        split_comb,
        sir.sir.parallel.is_some(),
    );
    let settle_called = settle_callees.iter().any(Option::is_some);
    let (event_callees, event_callee_tasks) = event_callee_slots(
        sir,
        &task_bindings,
        &settle_callees,
        speculative_callees,
        capture_trace,
    );
    let event_called = !event_callee_tasks.is_empty();
    let event_callee_task_set: HashSet<usize> = event_callee_tasks.iter().copied().collect();
    let shared_callees: Vec<bool> = settle_callees
        .iter()
        .zip(&event_callees)
        .map(|(settle, event)| settle.is_some() || event.is_some())
        .collect();
    let kernel_slots = callee_base + shared_callees.iter().filter(|&&shared| !shared).count();
    // Outlining amortizes the dominant circuit across all derived edges.
    // Keep small circuits inline, where cross-boundary optimization is cheap.
    let comb_instructions = sir
        .sir
        .updates
        .observe
        .iter()
        .flat_map(|unit| unit.blocks.values())
        .map(|block| block.instructions.len())
        .sum::<usize>();
    let outline_comb = cfg!(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )) && !sir.deferred_derived_edges.is_empty()
        && comb_instructions >= outline_threshold;
    let dual_entry_comb = dual_entry_kernels && (outline_comb || settle_called);
    let outlined_comb = if outline_comb {
        Some(outlined_comb_caller(kernel_slots, dual_entry_comb)?)
    } else {
        None
    };
    // An FF task too large for one native function compiles as chunks its
    // function calls in order (`split_units`), at the slots after the
    // settle's chunks.
    let splits_tasks = NATIVE_REGIONS && !capture_trace;
    let mut next_split_slot = kernel_slots
        + usize::from(outline_comb || split_comb || settle_called)
        + if split_comb {
            sir.sir.updates.observe.len()
        } else {
            0
        };
    let mut next_split_chunk = 0usize;
    let task_splits = compile_tasks
        .iter()
        .map(|task| {
            if !splits_tasks || task.merge_kind == NativeMergeKind::FromInputs {
                return None;
            }
            let count = split_units(&task.units, split_limit)?.len();
            if options.x86_options.diagnostics.phase_timing {
                tracing::debug!(
                    "[native-timing] split task label={} units={} chunks={count}",
                    task.label,
                    task.units.len()
                );
            }
            let first_slot = next_split_slot;
            next_split_slot += count;
            let chunk_base = next_split_chunk;
            next_split_chunk += count;
            Some(TaskSplit {
                first_slot,
                chunk_base,
                count,
                limit: split_limit,
            })
        })
        .collect::<Vec<_>>();
    let event_callee_slot_base = next_split_slot;
    let pure_rtl_callees: Vec<bool> = sir
        .scheduler_callees
        .iter()
        .enumerate()
        .map(|(idx, callee)| {
            speculative_callees
                && !shared_callees[idx]
                && sir
                    .scheduler_callee_roles
                    .get(idx)
                    .is_some_and(|role| super::super::speculative_2s::is_rtl_callee_role(role))
                && super::super::speculative_2s::is_pure_rtl_unit(callee)
                && scheduler_callees_called(callee, crate::scheduler::CALLEE_PLACEHOLDER)
                    .next()
                    .is_none()
        })
        .collect();
    let mut compiled_callee_indices: Vec<usize> = Vec::new();
    let mut next_compiled = callee_base;
    let callee_calls: Vec<u32> = settle_callees
        .iter()
        .zip(&event_callees)
        .enumerate()
        .map(|(callee_idx, (settle, event))| match (settle, event) {
            (Some(offset), _) => kernel_call(
                kernel_slots + offset,
                (*offset != 0 || dual_entry_comb) && !speculative_callees,
            ),
            (None, Some(index)) => kernel_call(event_callee_slot_base + index, dual_entry_kernels),
            (None, None) => {
                compiled_callee_indices.push(callee_idx);
                next_compiled += 1;
                kernel_call(next_compiled - 1, !pure_rtl_callees[callee_idx])
            }
        })
        .collect::<Result<_, _>>()?;
    let callee_jits = compile_scheduler_callees(
        sir,
        &shared_callees,
        &pure_rtl_callees,
        &callee_calls,
        layout,
        options,
        capture_trace,
        pgo_config,
        cancel,
    )?;
    let callee_names = scheduler_callee_names(sir, &shared_callees);
    // The compiled scheduler calls them, and so does a testbench unit that
    // inlines it. Their calls are bound in the copy that compiling a unit
    // makes (see `prepare_merged_sir`).
    let bound_callers: HashSet<usize> = if callee_calls.is_empty() {
        HashSet::default()
    } else {
        sir.sir
            .processes
            .iter()
            .enumerate()
            .filter(|(_, unit)| calls_scheduler_callees(unit))
            .map(|(index, _)| index)
            .collect()
    };
    let callee_sizes: Vec<usize> = callee_jits.iter().map(|code| code.arena_end).collect();
    let task_sizes = compile_tasks
        .iter()
        .map(|task| size(&task.units))
        .collect::<Vec<_>>();
    let max_task_blocks = task_sizes.iter().map(|size| size.0).max().unwrap_or(0);
    let max_task_instructions = task_sizes.iter().map(|size| size.1).max().unwrap_or(0);
    let max_instructions = comb_size.1.max(max_task_instructions);
    let large = |size: (usize, usize)| size.0 >= 65_536 || size.1 >= 131_072;
    let release_pages = || {
        // Measure usable capacity after returning unused large-compiler pages.
        // Small single-worker builds must not trim unrelated process heaps.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if large(comb_size) || large((max_task_blocks, max_task_instructions)) {
            unsafe {
                libc::malloc_trim(0);
            }
        }
    };
    let split_chunks = SplitChunks::default();
    let derived_model = (!sir.deferred_derived_edges.is_empty()).then(|| {
        celox_design::schedule::ScheduleModel::derive(&sir.design, &sir.runtime().runtime_schema)
    });
    let process_sizes = expanded_process_sizes(sir, outline_comb, comb_blocks, comb_instructions);
    let max_process_blocks = process_sizes.iter().map(|size| size.0).max().unwrap_or(0);
    let max_process_instructions = process_sizes.iter().map(|size| size.1).max().unwrap_or(0);
    // The resource budget already includes overlapping SIR/MIR copies.
    // Use the expanded size, rather than the tiny reserved process entry.
    let mut process_order = (0..process_sizes.len()).collect::<Vec<_>>();
    process_order.sort_by_key(|&index| std::cmp::Reverse(process_sizes[index]));
    // Without an outlined comb the process units depend on no other compiled
    // code: they join the first parallel phase instead of waiting for it.
    let pool_processes = !outline_comb && !settle_called && !event_called;
    let compile_process = |index: usize, process_options: &crate::backend::X86BackendOptions| {
        let unit = &sir.sir.processes[index];
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        // Expand, compile, then drop just this edge's SIR. Retaining every
        // expansion makes memory scale with circuit size times edge count.
        let generated = sir
            .deferred_derived_edges
            .get(&index)
            .map(|edge| {
                let model = derived_model.as_ref().expect("deferred edge model");
                if let Some(comb) = &outlined_comb {
                    edge.generate_with_comb(sir, model, comb)
                } else {
                    edge.generate(sir, model)
                }
                .map_err(codegen_message)
            })
            .transpose()?;
        let unit = generated.as_ref().unwrap_or(unit);
        // The compiled scheduler calls its callees, compiled before it.
        let scheduler_options;
        let (unit, process_options, scheduler_calls) = if bound_callers.contains(&index) {
            scheduler_options = process_options
                .clone()
                .with_native_callees(callee_sizes.iter().copied());
            (
                &sir.sir.processes[index],
                &scheduler_options,
                Some(&callee_calls[..]),
            )
        } else {
            (unit, process_options, None)
        };
        let proc_name = format!("process[{index}]");
        compile_unit_refs_with_entry(
            &[unit],
            layout,
            options.four_state,
            &proc_name,
            &proc_name,
            NativeMergeKind::Complete,
            process_options,
            capture_trace,
            pgo_config,
            &options.optimize_options.diagnostics,
            cancel,
            NativeEntryMode::Host,
            scheduler_calls,
            &mut |_| {},
        )
    };
    release_pages();
    let pooled = if pool_processes {
        process_sizes.len()
    } else {
        0
    };
    let pool_blocks = max_task_blocks.max(if pool_processes {
        max_process_blocks
    } else {
        0
    });
    let pool_instructions = max_task_instructions.max(if pool_processes {
        max_process_instructions
    } else {
        0
    });
    let workers = super::super::compile_resources::workers_with_primary(
        options.optimize_options.compile_threads(),
        comb_size,
        (pool_blocks, pool_instructions),
        compile_tasks.len() + pooled,
    );
    let serial = workers == 1;
    // Start expensive functions early so the final fused function does not
    // sit behind short FF entries. Stable task identities preserve image order.
    // Pool entries at and past `ff_count` are process units.
    let ff_count = compile_tasks.len();
    let mut task_order = (0..ff_count + pooled).collect::<Vec<_>>();
    task_order.sort_by_key(|&id| {
        std::cmp::Reverse(if id < ff_count {
            compile_tasks[id]
                .units
                .iter()
                .map(|unit| unit.blocks.len())
                .sum::<usize>()
        } else {
            process_sizes[id - ff_count].0
        })
    });
    if options.x86_options.diagnostics.phase_timing {
        tracing::debug!(
            "[native-timing] compile_program serial={serial} workers={workers} comb_blocks={comb_blocks} max_task_blocks={max_task_blocks} max_instructions={max_instructions} ff_tasks={} settle_partitions={} settle_check={}",
            compile_tasks.len(),
            sir.runtime()
                .runtime_schema
                .settle_partitions
                .as_ref()
                .map_or(0, |s| s.partitions),
            layout.settle_check(),
        );
    }
    let mut comb_chunk_jits = Vec::new();
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped compile worker threads in compile_program claim the next FF/process task from this shared counter"
    )]
    let next_task = AtomicUsize::new(0);
    let mut pooled_process_jits = None;
    let comb_entry_mode = if dual_entry_comb {
        NativeEntryMode::Dual
    } else {
        NativeEntryMode::Host
    };
    let (comb_jit, compiled_ff_codes) = if split_comb {
        compile_split_comb(
            sir,
            layout,
            options,
            pgo_config,
            cancel,
            &compile_tasks,
            &task_names,
            &task_sizes,
            &size,
            kernel_slots,
            &mut comb_chunk_jits,
            &task_splits,
            &split_chunks,
            speculative_callees,
            comb_entry_mode,
            dual_entry_kernels,
            &event_callee_task_set,
        )?
    } else if serial {
        let comb_jit = compile_units_with_entry(
            &sir.sir.updates.observe,
            layout,
            options.four_state,
            "eval_comb",
            "eval_comb",
            &options.x86_options,
            capture_trace,
            pgo_config,
            &options.optimize_options.diagnostics,
            cancel,
            comb_entry_mode,
        )?;
        let mut compiled = HashMap::default();
        let mut previous_large = large(comb_size);
        for (task_id, task) in compile_tasks.iter().enumerate() {
            if previous_large {
                release_pages();
            }
            previous_large = large(task_sizes[task_id]);
            let entry_mode = if dual_entry_kernels && event_callee_task_set.contains(&task_id) {
                NativeEntryMode::Dual
            } else {
                NativeEntryMode::Host
            };
            let code = compile_ff_task(
                task_id,
                task,
                &task_names[task_id],
                task_splits[task_id],
                &split_chunks,
                layout,
                options.four_state,
                &options.x86_options,
                capture_trace,
                pgo_config,
                &options.optimize_options.diagnostics,
                cancel,
                entry_mode,
            )?;
            compiled.insert(task_id, code);
        }
        (comb_jit, compiled)
    } else {
        compile_comb_and_tasks_threaded(
            sir,
            layout,
            options,
            capture_trace,
            pgo_config,
            cancel,
            &compile_tasks,
            &task_names,
            &task_order,
            workers,
            ff_count,
            pooled,
            &compile_process,
            &next_task,
            &mut pooled_process_jits,
            &task_splits,
            &split_chunks,
            comb_entry_mode,
            dual_entry_kernels,
            &event_callee_task_set,
        )?
    };
    release_pages();
    // A foreign-interface image can request per-unit entries so force/release
    // can reapply overrides between procedural store boundaries. Ordinary
    // images do not compile or retain this duplicate combinational code.
    let comb_unit_jits = compile_force_comb_units(sir, layout, options, cancel)?;
    // Return completed codegen's allocator pages before budgeting the process
    // workers. Small designs leave unrelated process heaps alone.
    release_pages();
    let event_callee_arenas: Vec<usize> = event_callee_tasks
        .iter()
        .filter_map(|task_id| compiled_ff_codes.get(task_id).map(|code| code.arena_end))
        .collect();
    let process_jits = match pooled_process_jits {
        Some(jits) => jits,
        None => compile_remaining_processes(
            options,
            outline_comb || settle_called,
            &comb_jit,
            &comb_chunk_jits,
            &event_callee_arenas,
            max_process_blocks,
            max_process_instructions,
            &process_sizes,
            &process_order,
            &compile_process,
        )?,
    };
    let split_chunk_jits = split_chunks
        .into_inner()
        .map_err(|_| codegen_message("native FF chunk collection poisoned"))?
        .into_values()
        .flatten()
        .collect::<Vec<_>>();
    // When a compiled scheduler calls kernel slots directly, lane 0 can execute
    // while the scheduler's own spills are live on the stack; keep every lane's
    // spill arena strictly above all compiled process arenas.
    let scheduler_arena_floor = (!bound_callers.is_empty())
        .then(|| {
            process_jits
                .iter()
                .map(|code| code.arena_end)
                .max()
                .unwrap_or(0)
        })
        .filter(|&end| end > 0);
    let lane_kernels =
        super::super::lanes::compile_lane_kernels(sir, options, cancel, scheduler_arena_floor)?;
    let clock_alias_jits = compile_clock_aliases(sir, layout, options, cancel, &force_bindings)?;
    let scheduler_callee_arena_ceiling = if bound_callers.is_empty() {
        usize::MAX
    } else {
        callee_sizes
            .iter()
            .copied()
            .chain((outline_comb || settle_called).then_some(comb_jit.arena_end))
            .chain(
                (outline_comb || settle_called)
                    .then(|| comb_chunk_jits.iter().map(|code| code.arena_end))
                    .into_iter()
                    .flatten(),
            )
            .chain(event_callee_arenas.iter().copied())
            .max()
            .unwrap_or(0)
    };
    assemble_program_image(
        sir,
        layout,
        options,
        capture_trace,
        pgo_config,
        cancel,
        comb_jit,
        compiled_ff_codes,
        compile_tasks,
        &task_names,
        task_bindings,
        force_bindings,
        function_jits,
        lazy_functions,
        callee_jits,
        callee_names,
        &compiled_callee_indices,
        &pure_rtl_callees,
        comb_chunk_jits,
        split_chunk_jits,
        event_callee_tasks,
        comb_unit_jits,
        process_jits,
        clock_alias_jits,
        lane_kernels,
        outline_comb,
        split_comb,
        settle_called,
        speculative_callees,
        dual_entry_comb,
        dual_entry_kernels,
        scheduler_callee_arena_ceiling,
    )
}

/// Name each block symbol `<function>.bb<N>` of the compiled scheduler
/// after what runs in SIR block `N` (`LaidOutProgram::scheduler_block_roles`,
/// the narrowest range holding it): native blocks keep the ids of the SIR
/// blocks they lower, and blocks the backend adds keep their plain names.
fn name_scheduler_blocks(symbols: &mut [NativeCodeSymbol], roles: &[(usize, usize, String)]) {
    for symbol in symbols {
        let Some(block) = symbol
            .name
            .rsplit_once(".bb")
            .and_then(|(_, block)| block.parse::<usize>().ok())
        else {
            continue;
        };
        if let Some((_, _, role)) = roles
            .iter()
            .filter(|(start, end, _)| (*start..*end).contains(&block))
            .min_by_key(|(start, end, _)| end - start)
        {
            symbol.name = format!("{} {role}", symbol.name);
        }
    }
}

/// The names of the native functions of the scheduler's callees that are
/// not the settle, in their order: their index and what the scheduler runs
/// in them ([`LaidOutProgram::scheduler_callee_roles`]).
fn scheduler_callee_names(sir: &LaidOutProgram, shared_callees: &[bool]) -> Vec<String> {
    shared_callees
        .iter()
        .enumerate()
        .filter(|(_, shared)| !**shared)
        .enumerate()
        .map(
            |(index, (callee, _))| match sir.scheduler_callee_roles.get(callee) {
                Some(role) => format!("scheduler_callee[{index}] {role}"),
                None => format!("scheduler_callee[{index}]"),
            },
        )
        .collect()
}

/// Compile the bodies the compiled scheduler calls
/// ([`LaidOutProgram::scheduler_callees`]) in parallel, in the order of
/// their slots. A callee may call other callees, `calls` binding them as in
/// the scheduler: those compile first, and its private arena lies above
/// theirs, as a caller's must. It may not call the settle's own code, which
/// compiles after the callees.
#[allow(clippy::too_many_arguments)]
fn compile_scheduler_callees(
    sir: &LaidOutProgram,
    shared_callees: &[bool],
    pure_rtl_callees: &[bool],
    calls: &[u32],
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    capture_trace: bool,
    pgo: CompilePgoConfig<'_>,
    cancel: Option<&CompileCancel>,
) -> Result<Vec<CompiledNativeFunction>, SimulatorError> {
    let compiled: Vec<usize> = (0..sir.scheduler_callees.len())
        .filter(|&callee| !shared_callees[callee])
        .collect();
    if compiled.is_empty() {
        return Ok(Vec::new());
    }
    let callees: Vec<_> = compiled
        .iter()
        .map(|&callee| &sir.scheduler_callees[callee])
        .collect();
    // The compiled callees each calls, by their index in `callees`.
    let position: HashMap<usize, usize> = compiled
        .iter()
        .enumerate()
        .map(|(index, &callee)| (callee, index))
        .collect();
    let called: Vec<Vec<usize>> = callees
        .iter()
        .map(|unit| {
            let mut called = scheduler_callees_called(unit, crate::scheduler::CALLEE_PLACEHOLDER)
                .map(|callee| {
                    position.get(&callee).copied().ok_or_else(|| {
                        codegen_message("a native scheduler callee calls the settle's own code")
                    })
                })
                .collect::<Result<Vec<usize>, _>>()?;
            called.sort_unstable();
            called.dedup();
            Ok(called)
        })
        .collect::<Result<_, SimulatorError>>()?;
    // Each callee compiles in the level after those it calls.
    let mut levels: Vec<Option<usize>> = vec![None; callees.len()];
    let mut assigned = 0;
    while assigned < callees.len() {
        let before = assigned;
        for index in 0..callees.len() {
            if levels[index].is_some() {
                continue;
            }
            if let Some(level) = called[index]
                .iter()
                .map(|&callee| levels[callee].map(|level| level + 1))
                .try_fold(0, |deepest, level| level.map(|level| deepest.max(level)))
            {
                levels[index] = Some(level);
                assigned += 1;
            }
        }
        if assigned == before {
            return Err(codegen_message(
                "native scheduler callees call each other in a cycle",
            ));
        }
    }
    let levels: Vec<usize> = levels.into_iter().map(Option::unwrap).collect();
    let sizes = callees
        .iter()
        .map(|unit| {
            (
                unit.blocks.len(),
                unit.blocks
                    .values()
                    .map(|block| block.instructions.len())
                    .sum::<usize>(),
            )
        })
        .collect::<Vec<_>>();
    let max_blocks = sizes.iter().map(|size| size.0).max().unwrap_or(0);
    let max_instructions = sizes.iter().map(|size| size.1).max().unwrap_or(0);
    let workers = super::super::compile_resources::workers(
        options.optimize_options.compile_threads(),
        &sizes,
        0,
    );
    if options.x86_options.diagnostics.phase_timing {
        tracing::debug!(
            "[native-timing] scheduler_callees workers={workers} units={} max_blocks={max_blocks} max_instructions={max_instructions} levels={}",
            callees.len(),
            levels.iter().max().map_or(0, |deepest| deepest + 1)
        );
    }
    let mut jits: Vec<Option<CompiledNativeFunction>> = (0..callees.len()).map(|_| None).collect();
    for level in 0..=levels.iter().copied().max().unwrap_or(0) {
        let members: Vec<usize> = (0..callees.len())
            .filter(|&index| levels[index] == level)
            .collect();
        let mut order = (0..members.len()).collect::<Vec<_>>();
        order.sort_by_key(|&task| {
            let (blocks, instructions) = sizes[members[task]];
            std::cmp::Reverse(super::super::compile_resources::compile_cost(
                blocks,
                instructions,
            ))
        });
        let compiled_before = &jits;
        let level_jits = super::super::compile_resources::compile_tasks_with(
            &order,
            workers,
            || (),
            |_, task| {
                let index = members[task];
                let caller_options;
                let (x86_options, calls) =
                    if called[index].is_empty() {
                        (&options.x86_options, None)
                    } else {
                        caller_options = options.x86_options.clone().with_native_callees(
                            called[index].iter().map(|&callee| {
                                compiled_before[callee]
                                    .as_ref()
                                    .expect("a callee compiles before its callers")
                                    .arena_end
                            }),
                        );
                        (&caller_options, Some(calls))
                    };
                let entry_mode = if NATIVE_REGIONS && !pure_rtl_callees[compiled[index]] {
                    NativeEntryMode::Region
                } else {
                    NativeEntryMode::Host
                };
                let callee_name = format!("scheduler_callee[{index}]");
                compile_unit_refs_with_entry(
                    &[callees[index]],
                    layout,
                    options.four_state,
                    &callee_name,
                    &callee_name,
                    NativeMergeKind::Complete,
                    x86_options,
                    capture_trace,
                    pgo,
                    &options.optimize_options.diagnostics,
                    cancel,
                    entry_mode,
                    calls,
                    &mut |_| {},
                )
            },
        )
        .map_err(|_| codegen_message("native scheduler callee compile thread panicked"))??;
        for (task, jit) in level_jits.into_iter().enumerate() {
            jits[members[task]] = Some(jit);
        }
    }
    Ok(jits.into_iter().map(Option::unwrap).collect())
}

/// Indices within the scheduler's callee table. The hotspot generator
/// places this table directly after the program's external functions.
pub(super) fn scheduler_callees_called(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    base: u32,
) -> impl Iterator<Item = usize> + '_ {
    unit.blocks
        .values()
        .flat_map(|block| &block.instructions)
        .filter_map(move |instruction| match instruction {
            SIRInstruction::ExternCall { func, .. } => {
                celox_sir::extern_abi::native_kernel_index(*func)?
                    .checked_sub(base)
                    .map(|index| index as usize)
            }
            _ => None,
        })
}

/// Whether `unit` calls a callee of the compiled scheduler
/// ([`crate::scheduler::CALLEE_PLACEHOLDER`]).
fn calls_scheduler_callees(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    unit.blocks
        .values()
        .flat_map(|block| &block.instructions)
        .any(|instruction| {
            matches!(instruction, SIRInstruction::ExternCall { func, .. }
                if celox_sir::extern_abi::native_kernel_index(*func)
                    .is_some_and(|index| index >= crate::scheduler::CALLEE_PLACEHOLDER))
        })
}

/// Bind the scheduler's generated calls to their linked entries. A whole
/// settle shared with the host uses its public entry; private regions do not.
pub(super) fn bind_scheduler_callees(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    base: u32,
    calls: &[u32],
) -> Result<(), SimulatorError> {
    for instruction in unit
        .blocks
        .values_mut()
        .flat_map(|block| &mut block.instructions)
    {
        if let SIRInstruction::ExternCall { func, .. } = instruction
            && let Some(index) = celox_sir::extern_abi::native_kernel_index(*func)
            && let Some(callee) = index.checked_sub(base)
        {
            *func = *calls
                .get(callee as usize)
                .ok_or_else(|| codegen_message("unbound scheduler callee"))?;
        }
    }
    Ok(())
}

/// Compile the function units of a program, in the order of their slots.
fn compile_function_units(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
) -> Result<Vec<CompiledNativeFunction>, SimulatorError> {
    if sir.sir.functions.is_empty() {
        return Ok(Vec::new());
    }
    let functions = &sir.sir.functions;
    let sizes = functions
        .iter()
        .map(|function| {
            (
                function.unit.blocks.len(),
                function
                    .unit
                    .blocks
                    .values()
                    .map(|block| block.instructions.len())
                    .sum::<usize>(),
            )
        })
        .collect::<Vec<_>>();
    let max_blocks = sizes.iter().map(|size| size.0).max().unwrap_or(0);
    let max_instructions = sizes.iter().map(|size| size.1).max().unwrap_or(0);
    // Each worker compiles with a copy of the layout (below).
    let workers = super::super::compile_resources::workers(
        options.optimize_options.compile_threads(),
        &sizes,
        super::super::compile_resources::layout_bytes(layout),
    );
    if options.x86_options.diagnostics.phase_timing {
        tracing::debug!(
            "[native-timing] function_compile workers={workers} units={} max_blocks={max_blocks} max_instructions={max_instructions}",
            functions.len()
        );
    }
    // The costliest first, so that the last functions a worker takes are
    // small, by the cost the worker count is sized by.
    let mut order = (0..functions.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| {
        let (blocks, instructions) = sizes[index];
        std::cmp::Reverse(super::super::compile_resources::compile_cost(
            blocks,
            instructions,
        ))
    });
    // One layout serves every function a worker compiles in turn: each places
    // the objects of its frame slots in it while it is compiled. A copy per
    // function would copy the whole state's layout once per function.
    super::super::compile_resources::compile_tasks_with(
        &order,
        workers,
        || layout.clone(),
        |function_layout, index| {
            compile_function_unit(
                &functions[index].unit,
                function_layout,
                options,
                index,
                cancel,
            )
        },
    )
    .map_err(|_| codegen_message("native function compile thread panicked"))?
}

/// Compile function unit `index` of a program, with `options` from
/// [`function_options`]. `layout` is a copy of the program's layout, which
/// holds the objects of the unit's frame slots while it is compiled.
pub(super) fn compile_function_unit(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &mut MemoryLayout,
    options: &SimulatorOptions,
    index: usize,
    cancel: Option<&CompileCancel>,
) -> Result<CompiledNativeFunction, SimulatorError> {
    let mut function_options = options.x86_options.clone();
    function_options.function = Some(celox_sir::FunctionId(
        u32::try_from(index).map_err(|_| codegen_message("too many function units"))?,
    ));
    let frame = &function_options
        .functions
        .as_deref()
        .ok_or_else(|| codegen_message("function units without their frames"))?
        .frames[index];
    let placed = emit::place_frame_slots(layout, frame).map_err(codegen_message)?;
    let compiled = compile_unit_refs(
        &[unit],
        layout,
        options.four_state,
        &format!("function[{index}]"),
        NativeMergeKind::Complete,
        &function_options,
        false,
        &options.optimize_options.diagnostics,
        cancel,
    );
    emit::remove_frame_slots(layout, &placed);
    compiled
}

/// The unit a derived edge inlines instead of combinational logic outlined
/// into a kernel of its own: a call of that kernel.
fn outlined_comb_caller(
    kernel_slots: usize,
    internal: bool,
) -> Result<[ExecutionUnit<RegionedAbsoluteAddr>; 1], SimulatorError> {
    let mut builder = celox_sir::SIRBuilder::new();
    builder.emit(SIRInstruction::ExternCall {
        dst: None,
        func: kernel_call(kernel_slots, internal)?,
        args: Vec::new(),
    });
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    Ok([ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    }])
}

/// The chunks of the split FF tasks, by task (see [`compile_ff_task`]): the
/// compile workers hand them to the image assembly.
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: the compile workers of the FF tasks hand the chunks of split tasks to the image assembly"
)]
type SplitChunks = std::sync::Mutex<std::collections::BTreeMap<usize, Vec<CompiledNativeFunction>>>;

/// How an FF task compiles as chunks (`split_units` with `limit`): `count`
/// of them, at the slots from `first_slot`.
#[derive(Clone, Copy)]
pub(super) struct TaskSplit {
    first_slot: usize,
    chunk_base: usize,
    count: usize,
    limit: usize,
}

/// Compile FF task `task_id` as one function, or, with `split`, its chunks
/// into `chunks`, under the task, and a function that calls them in order.
#[allow(clippy::too_many_arguments)]
fn compile_ff_task(
    task_id: usize,
    task: &NativeCompileTask<'_>,
    pgo_name: &str,
    split: Option<TaskSplit>,
    chunks: &SplitChunks,
    layout: &MemoryLayout,
    four_state: bool,
    x86_options: &crate::backend::X86BackendOptions,
    capture_trace: bool,
    pgo: CompilePgoConfig<'_>,
    diagnostics: &crate::optimizer::SirDiagnostics,
    cancel: Option<&CompileCancel>,
    entry_mode: NativeEntryMode,
) -> Result<CompiledNativeFunction, SimulatorError> {
    let Some(TaskSplit {
        first_slot,
        chunk_base,
        count,
        limit,
    }) = split
    else {
        if !capture_trace {
            let stripped: Vec<_> = task
                .units
                .iter()
                .map(|unit| crate::settle::without_shadow_commits(unit))
                .collect();
            let refs: Vec<_> = stripped.iter().map(|unit| unit.as_ref()).collect();
            return compile_unit_refs_with_entry(
                &refs,
                layout,
                four_state,
                task.label,
                pgo_name,
                task.merge_kind,
                x86_options,
                false,
                pgo,
                diagnostics,
                cancel,
                entry_mode,
                None,
                &mut |_| {},
            );
        }
        return compile_unit_refs_with_entry(
            &task.units,
            layout,
            four_state,
            task.label,
            pgo_name,
            task.merge_kind,
            x86_options,
            capture_trace,
            pgo,
            diagnostics,
            cancel,
            entry_mode,
            None,
            &mut |_| {},
        );
    };
    let units = split_units(&task.units, limit)
        .filter(|units| units.len() == count)
        .ok_or_else(|| codegen_message("an FF task planned as split did not split the same way"))?;
    let label = format!("{}_chunk", task.label);
    let mut compiled = Vec::with_capacity(count);
    for (chunk_idx, unit) in units.into_iter().enumerate() {
        let unit = crate::settle::without_shadow_commits(&unit);
        let chunk_pgo_name = format!("ff_chunk[{}]", chunk_base + chunk_idx);
        let chunk_entry = if NATIVE_REGIONS {
            NativeEntryMode::Region
        } else {
            NativeEntryMode::Host
        };
        compiled.push(compile_unit_refs_with_entry(
            &[unit.as_ref()],
            layout,
            four_state,
            &label,
            &chunk_pgo_name,
            task.merge_kind,
            x86_options,
            false,
            pgo,
            diagnostics,
            cancel,
            chunk_entry,
            None,
            &mut |_| {},
        )?);
    }
    let mut builder = celox_sir::SIRBuilder::new();
    for index in 0..count {
        builder.emit(SIRInstruction::ExternCall {
            dst: None,
            func: kernel_call(first_slot + index, true)?,
            args: Vec::new(),
        });
    }
    builder.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = builder.drain();
    let caller = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    let caller_options = x86_options
        .clone()
        .with_native_callees(compiled.iter().map(|code| code.arena_end));
    let code = compile_unit_refs_with_entry(
        &[&caller],
        layout,
        four_state,
        task.label,
        pgo_name,
        NativeMergeKind::Complete,
        &caller_options,
        false,
        pgo,
        diagnostics,
        cancel,
        entry_mode,
        None,
        &mut |_| {},
    )?;
    chunks
        .lock()
        .map_err(|_| codegen_message("native FF chunk collection poisoned"))?
        .insert(task_id, compiled);
    Ok(code)
}

/// Blocks and instructions of each process unit as it is compiled: a
/// deferred derived edge counts expanded.
fn expanded_process_sizes(
    sir: &LaidOutProgram,
    outline_comb: bool,
    comb_blocks: usize,
    comb_instructions: usize,
) -> Vec<(usize, usize)> {
    sir.sir
        .processes
        .iter()
        .enumerate()
        .map(|(index, unit)| {
            sir.deferred_derived_edges.get(&index).map_or_else(
                || {
                    (
                        unit.blocks.len(),
                        unit.blocks
                            .values()
                            .map(|block| block.instructions.len())
                            .sum(),
                    )
                },
                |edge| {
                    if outline_comb {
                        // The recipe estimate includes two complete comb
                        // copies. Both now use a single call; its fixed CFG
                        // allowance already covers those call instructions.
                        (
                            edge.blocks.saturating_sub(comb_blocks.saturating_mul(2)),
                            edge.instructions
                                .saturating_sub(comb_instructions.saturating_mul(2)),
                        )
                    } else {
                        (edge.blocks, edge.instructions)
                    }
                },
            )
        })
        .collect::<Vec<_>>()
}

/// Compile each combinational unit as a kernel of its own, on one pool with
/// the FF tasks, and the `eval_comb` that calls them. Returns that caller
/// and the FF functions by task; the kernels go to `comb_chunk_jits`.
#[allow(clippy::too_many_arguments)]
fn compile_split_comb(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    pgo: CompilePgoConfig<'_>,
    cancel: Option<&CompileCancel>,
    compile_tasks: &[NativeCompileTask<'_>],
    task_names: &[String],
    task_sizes: &[(usize, usize)],
    size: &impl Fn(&[&ExecutionUnit<RegionedAbsoluteAddr>]) -> (usize, usize),
    kernel_slots: usize,
    comb_chunk_jits: &mut Vec<CompiledNativeFunction>,
    task_splits: &[Option<TaskSplit>],
    split_chunks: &SplitChunks,
    speculative_callees: bool,
    comb_entry_mode: NativeEntryMode,
    dual_entry_kernels: bool,
    event_callee_task_set: &HashSet<usize>,
) -> Result<
    (
        CompiledNativeFunction,
        HashMap<usize, CompiledNativeFunction>,
    ),
    SimulatorError,
> {
    let ff_count = compile_tasks.len();
    let sizes = task_sizes
        .iter()
        .copied()
        .chain(sir.sir.updates.observe.iter().map(|unit| size(&[unit])))
        .collect::<Vec<_>>();
    let mut order = (0..sizes.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(sizes[index]));
    let workers = super::super::compile_resources::workers(
        options.optimize_options.compile_threads(),
        &sizes,
        0,
    );
    if options.x86_options.diagnostics.phase_timing {
        tracing::debug!(
            "[native-timing] comb_chunks={} workers={workers}",
            sir.sir.updates.observe.len()
        );
    }
    let codes = super::super::compile_resources::compile_tasks(&order, workers, |index| {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        if index < ff_count {
            let entry_mode = if dual_entry_kernels && event_callee_task_set.contains(&index) {
                NativeEntryMode::Dual
            } else {
                NativeEntryMode::Host
            };
            compile_ff_task(
                index,
                &compile_tasks[index],
                &task_names[index],
                task_splits[index],
                split_chunks,
                layout,
                options.four_state,
                &options.x86_options,
                false,
                pgo,
                &options.optimize_options.diagnostics,
                cancel,
                entry_mode,
            )
        } else {
            let chunk_idx = index - ff_count;
            let chunk_pgo_name = format!("eval_comb_chunk[{chunk_idx}]");
            let entry_mode = if NATIVE_REGIONS && !speculative_callees {
                NativeEntryMode::Region
            } else {
                NativeEntryMode::Host
            };
            compile_unit_refs_with_entry(
                &[&sir.sir.updates.observe[chunk_idx]],
                layout,
                options.four_state,
                "eval_comb_chunk",
                &chunk_pgo_name,
                NativeMergeKind::Partial,
                &options.x86_options,
                false,
                pgo,
                &options.optimize_options.diagnostics,
                cancel,
                entry_mode,
                None,
                &mut |_| {},
            )
        }
    })
    .map_err(|_| codegen_message("native compile worker panicked"))??;
    let mut compiled = HashMap::default();
    for (index, code) in codes.into_iter().enumerate() {
        if index < ff_count {
            compiled.insert(index, code);
        } else {
            comb_chunk_jits.push(code);
        }
    }
    let first_slot = kernel_slots + 1;
    let mut builder = celox_sir::SIRBuilder::new();
    for index in 0..comb_chunk_jits.len() {
        builder.emit(SIRInstruction::ExternCall {
            dst: None,
            func: kernel_call(first_slot + index, !speculative_callees)?,
            args: Vec::new(),
        });
    }
    builder.seal_block(SIRTerminator::Return);
    let caller_options = options
        .x86_options
        .clone()
        .with_native_callees(comb_chunk_jits.iter().map(|code| code.arena_end));
    let (blocks, register_map, _) = builder.drain();
    let comb = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks,
        register_map,
    };
    let root = compile_unit_refs_with_entry(
        &[&comb],
        layout,
        options.four_state,
        "eval_comb",
        "eval_comb",
        NativeMergeKind::Complete,
        &caller_options,
        false,
        pgo,
        &options.optimize_options.diagnostics,
        cancel,
        comb_entry_mode,
        None,
        &mut |_| {},
    )?;
    Ok((root, compiled))
}

/// Compile `eval_comb` on a thread of its own while a pool compiles the FF
/// tasks and, when they are pooled, the process units, which then go to
/// `pooled_process_jits`. Returns `eval_comb` and the FF functions by task.
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: scoped compile worker threads in compile_program claim the next FF/process task from this shared counter"
)]
#[allow(clippy::too_many_arguments)]
fn compile_comb_and_tasks_threaded(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    capture_trace: bool,
    pgo: CompilePgoConfig<'_>,
    cancel: Option<&CompileCancel>,
    compile_tasks: &[NativeCompileTask<'_>],
    task_names: &[String],
    task_order: &[usize],
    workers: usize,
    ff_count: usize,
    pooled: usize,
    compile_process: &(
         impl Fn(
        usize,
        &crate::backend::X86BackendOptions,
    ) -> Result<CompiledNativeFunction, SimulatorError>
         + Sync
     ),
    next_task: &AtomicUsize,
    pooled_process_jits: &mut Option<Vec<CompiledNativeFunction>>,
    task_splits: &[Option<TaskSplit>],
    split_chunks: &SplitChunks,
    comb_entry_mode: NativeEntryMode,
    dual_entry_kernels: bool,
    event_callee_task_set: &HashSet<usize>,
) -> Result<
    (
        CompiledNativeFunction,
        HashMap<usize, CompiledNativeFunction>,
    ),
    SimulatorError,
> {
    std::thread::scope(|scope| {
        let four_state = options.four_state;
        let x86_options = &options.x86_options;
        let comb_handle = scope.spawn(move || {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            compile_units_with_entry(
                &sir.sir.updates.observe,
                layout,
                four_state,
                "eval_comb",
                "eval_comb",
                x86_options,
                capture_trace,
                pgo,
                &options.optimize_options.diagnostics,
                cancel,
                comb_entry_mode,
            )
        });
        let task_worker_count = task_order.len().min(workers.saturating_sub(1));
        let task_handles = (0..task_worker_count)
            .map(|_| {
                let next_task = &next_task;
                let compile_tasks = &compile_tasks;
                let task_order = &task_order;
                let compile_process = &compile_process;
                scope.spawn(move || {
                    let mut compiled = Vec::new();
                    loop {
                        if cancelled(cancel) {
                            return Err(cancelled_error());
                        }
                        let index = next_task.fetch_add(1, Ordering::Relaxed);
                        let Some(&task_id) = task_order.get(index) else {
                            break;
                        };
                        if task_id >= ff_count {
                            let code = compile_process(task_id - ff_count, x86_options)?;
                            compiled.push((task_id, code));
                            continue;
                        }
                        let entry_mode =
                            if dual_entry_kernels && event_callee_task_set.contains(&task_id) {
                                NativeEntryMode::Dual
                            } else {
                                NativeEntryMode::Host
                            };
                        let code = compile_ff_task(
                            task_id,
                            &compile_tasks[task_id],
                            &task_names[task_id],
                            task_splits[task_id],
                            split_chunks,
                            layout,
                            four_state,
                            x86_options,
                            capture_trace,
                            pgo,
                            &options.optimize_options.diagnostics,
                            cancel,
                            entry_mode,
                        )?;
                        compiled.push((task_id, code));
                    }
                    Ok::<_, SimulatorError>(compiled)
                })
            })
            .collect::<Vec<_>>();

        let comb_jit = comb_handle
            .join()
            .map_err(|_| codegen_message("native eval_comb compile thread panicked"))??;
        let mut compiled_ff_codes = HashMap::default();
        let mut process_codes = Vec::new();
        for handle in task_handles {
            let compiled = handle
                .join()
                .map_err(|_| codegen_message("native FF compile thread panicked"))??;
            for (task_id, code) in compiled {
                if task_id < ff_count {
                    compiled_ff_codes.insert(task_id, code);
                } else {
                    process_codes.push((task_id - ff_count, code));
                }
            }
        }
        if pooled > 0 {
            process_codes.sort_unstable_by_key(|(index, _)| *index);
            *pooled_process_jits = Some(
                process_codes
                    .into_iter()
                    .map(|(_, code)| code)
                    .collect::<Vec<_>>(),
            );
        }
        Ok::<_, SimulatorError>((comb_jit, compiled_ff_codes))
    })
}

/// Compile the per-unit combinational entries a force-capable image
/// reapplies overrides between; an ordinary image has none.
fn compile_force_comb_units(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
) -> Result<Vec<CompiledNativeFunction>, SimulatorError> {
    let force_store_boundaries =
        options.native_force_support && options.optimize_options.opt_level() == crate::OptLevel::O0;
    let comb_runtime_units = if options.native_force_support {
        sir.sir
            .updates
            .observe
            .iter()
            .flat_map(|unit| {
                if force_store_boundaries {
                    split_comb_execution_unit(unit)
                } else {
                    vec![unit.clone()]
                }
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    comb_runtime_units
        .iter()
        .enumerate()
        .map(|(index, unit)| {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            compile_unit_refs(
                &[unit],
                layout,
                options.four_state,
                &format!("eval_comb_unit[{index}]"),
                NativeMergeKind::Complete,
                &options.x86_options,
                false,
                &options.optimize_options.diagnostics,
                cancel,
            )
        })
        .collect::<Result<Vec<_>, _>>()
}

/// Compile the process units the first pool did not: with an outlined
/// `eval_comb` they call it, so they wait for `comb_jit`.
#[allow(clippy::too_many_arguments)]
fn compile_remaining_processes(
    options: &SimulatorOptions,
    outline_comb: bool,
    comb_jit: &CompiledNativeFunction,
    comb_chunk_jits: &[CompiledNativeFunction],
    event_callee_arenas: &[usize],
    max_process_blocks: usize,
    max_process_instructions: usize,
    process_sizes: &[(usize, usize)],
    process_order: &[usize],
    compile_process: &(
         impl Fn(
        usize,
        &crate::backend::X86BackendOptions,
    ) -> Result<CompiledNativeFunction, SimulatorError>
         + Sync
     ),
) -> Result<Vec<CompiledNativeFunction>, SimulatorError> {
    let mut process_options = options.x86_options.clone();
    if outline_comb {
        // Nested functions must not overwrite the caller's spills, saved
        // registers, scratch values, or extern call area.
        process_options = process_options.with_native_callees(
            std::iter::once(comb_jit.arena_end)
                .chain(comb_chunk_jits.iter().map(|code| code.arena_end)),
        );
    }
    if !event_callee_arenas.is_empty() {
        process_options = process_options.with_native_callees(event_callee_arenas.iter().copied());
    }
    let process_workers = super::super::compile_resources::workers(
        options.optimize_options.compile_threads(),
        process_sizes,
        0,
    );
    if options.x86_options.diagnostics.phase_timing {
        tracing::debug!(
            "[native-timing] process_compile workers={process_workers} units={} max_blocks={max_process_blocks} max_instructions={max_process_instructions}",
            process_sizes.len()
        );
    }
    super::super::compile_resources::compile_tasks(process_order, process_workers, |index| {
        compile_process(index, &process_options)
    })
    .map_err(|_| codegen_message("native process compile thread panicked"))?
}

/// Compile the clock alias kernels of a two-state program without forces.
fn compile_clock_aliases(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
    force_bindings: &[NativeForceBinding],
) -> Result<Vec<(String, CompiledNativeFunction)>, SimulatorError> {
    let mut clock_alias_jits = Vec::new();
    if !options.four_state && !options.native_force_support && force_bindings.is_empty() {
        let (_, clocks) = crate::backend::event_ids(sir);
        for (id, clock) in clocks.into_iter().enumerate() {
            if let Some(units) = crate::clock_aliases::extract(sir, clock) {
                let name = format!("{}{}]", crate::clock_aliases::EXPORT_PREFIX, id);
                let compiled = compile_units(
                    &units,
                    layout,
                    false,
                    &name,
                    &options.x86_options,
                    false,
                    &options.optimize_options.diagnostics,
                    cancel,
                )?;
                clock_alias_jits.push((name, compiled));
            }
        }
    }
    Ok(clock_alias_jits)
}

/// Emit 64-bit block-counter instrumented code for all pending AOT PGO units
/// once the final `native_memory_size` is known, returning the serialized
/// instrumentation metadata and total `u64` counter buffer size in bytes.
#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
#[allow(clippy::too_many_arguments)]
fn finalize_aot_pgo_generate(
    native_memory_size: usize,
    options: &SimulatorOptions,
    cancel: Option<&CompileCancel>,
    comb_jit: &mut CompiledNativeFunction,
    callee_jits: &mut [CompiledNativeFunction],
    comb_chunk_jits: &mut [CompiledNativeFunction],
    split_chunk_jits: &mut [CompiledNativeFunction],
    process_jits: &mut [CompiledNativeFunction],
    compiled_ff_codes: &mut HashMap<usize, CompiledNativeFunction>,
    compiled_ff_keys: &[usize],
    task_names: &[String],
) -> Result<(Option<Vec<u8>>, usize), SimulatorError> {
    use super::super::online_pgo::aot::{
        AotPgoGenerateImageEntry, AotPgoGenerateImageMeta, encode_generate_meta,
    };

    #[derive(Clone, Copy)]
    enum TargetRef {
        Comb,
        Callee(usize),
        CombChunk(usize),
        SplitChunk(usize),
        Process(usize),
        FfTask(usize),
    }

    let counter_base = native_memory_size.next_multiple_of(64);
    let mut work: Vec<(TargetRef, String, AotPgoPendingUnit)> = Vec::new();
    if let Some(pending) = comb_jit.aot_pgo_pending.take() {
        work.push((TargetRef::Comb, "eval_comb".to_string(), pending));
    }
    for (idx, code) in callee_jits.iter_mut().enumerate() {
        if let Some(pending) = code.aot_pgo_pending.take() {
            work.push((
                TargetRef::Callee(idx),
                format!("scheduler_callee[{idx}]"),
                pending,
            ));
        }
    }
    for (idx, code) in comb_chunk_jits.iter_mut().enumerate() {
        if let Some(pending) = code.aot_pgo_pending.take() {
            work.push((
                TargetRef::CombChunk(idx),
                format!("eval_comb_chunk[{idx}]"),
                pending,
            ));
        }
    }
    for (idx, code) in split_chunk_jits.iter_mut().enumerate() {
        if let Some(pending) = code.aot_pgo_pending.take() {
            work.push((
                TargetRef::SplitChunk(idx),
                format!("ff_chunk[{idx}]"),
                pending,
            ));
        }
    }
    for (idx, code) in process_jits.iter_mut().enumerate() {
        if let Some(pending) = code.aot_pgo_pending.take() {
            work.push((TargetRef::Process(idx), format!("process[{idx}]"), pending));
        }
    }
    for &task_id in compiled_ff_keys {
        if let Some(code) = compiled_ff_codes.get_mut(&task_id)
            && let Some(pending) = code.aot_pgo_pending.take()
        {
            work.push((
                TargetRef::FfTask(task_id),
                task_names[task_id].clone(),
                pending,
            ));
        }
    }
    if work.is_empty() {
        return Ok((None, 0));
    }

    let mut plans = Vec::with_capacity(work.len());
    let mut entries = Vec::with_capacity(work.len());
    let mut counter_bases: Vec<Option<i32>> = Vec::with_capacity(work.len());
    let mut total_counters = 0usize;

    for (_, name, pending) in &work {
        let plan = pending.func.plan_instrumentation();
        let count = plan.num_counters();
        let byte_start = counter_base.checked_add(total_counters.saturating_mul(8));
        let byte_end = byte_start.and_then(|start| start.checked_add(count.saturating_mul(8)));
        if let (Some(start_off), Some(end_off)) = (byte_start, byte_end)
            && let Ok(base_i32) = i32::try_from(start_off)
            && i32::try_from(end_off).is_ok()
        {
            entries.push(AotPgoGenerateImageEntry {
                meta: pending.func.aot_instrument_meta(
                    name.clone(),
                    pending.pre_ra_cfg_hash,
                    &plan,
                ),
                counter_start: total_counters,
            });
            total_counters += count;
            counter_bases.push(Some(base_i32));
        } else {
            counter_bases.push(None);
        }
        plans.push(plan);
    }

    let mut order: Vec<usize> = (0..work.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(work[i].2.func.block_count()));
    let workers = options
        .optimize_options
        .compile_threads()
        .clamp(1, work.len().max(1));

    let emitted = super::super::compile_resources::compile_tasks(&order, workers, |idx| {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        let (_, _, ref pending) = work[idx];
        let plan = &plans[idx];
        let emission = if let Some(base_i32) = counter_bases[idx] {
            pending
                .func
                .emit_instrumented_u64(plan, base_i32, || cancelled(cancel))
        } else {
            pending.func.emit_plain(false, || cancelled(cancel))
        }
        .map_err(|source| {
            if matches!(source, emit::ChainedEmitError::Cancelled) {
                codegen_err(CodegenError::Cancelled)
            } else {
                codegen_err(CodegenError::NativePipeline { source })
            }
        })?;
        Ok(emission)
    })
    .map_err(|_| codegen_message("native AOT PGO instrumentation thread panicked"))??;

    for ((target, name, _), emission) in work.into_iter().zip(emitted) {
        let slot = match target {
            TargetRef::Comb => &mut *comb_jit,
            TargetRef::Callee(idx) => &mut callee_jits[idx],
            TargetRef::CombChunk(idx) => &mut comb_chunk_jits[idx],
            TargetRef::SplitChunk(idx) => &mut split_chunk_jits[idx],
            TargetRef::Process(idx) => &mut process_jits[idx],
            TargetRef::FfTask(task_id) => compiled_ff_codes
                .get_mut(&task_id)
                .expect("compiled FF task"),
        };
        let symbols = perf_symbols_for_emit_result(&name, &emission.native);
        slot.code = emission.native.code;
        slot.symbols = symbols;
        slot.required_native_features = emission.native.required_image_features;
        slot.region_entry_offset = emission.native.region_entry_offset;
        slot.hot_text_size = emission.native.hot_text_size;
    }

    if entries.is_empty() || total_counters == 0 {
        return Ok((None, 0));
    }
    let meta = AotPgoGenerateImageMeta {
        total_counters,
        entries,
    };
    let encoded = encode_generate_meta(&meta);
    let counter_bytes = total_counters.saturating_mul(8);
    Ok((encoded, counter_bytes))
}

/// Pack every compiled function into one image and bind the events, the
/// kernels and the runtime schema of the program to their offsets in it.
#[allow(clippy::too_many_arguments)]
fn assemble_program_image(
    sir: &LaidOutProgram,
    layout: &MemoryLayout,
    options: &SimulatorOptions,
    capture_trace: bool,
    pgo_config: CompilePgoConfig<'_>,
    cancel: Option<&CompileCancel>,
    #[cfg_attr(
        not(any(
            feature = "x86_64-codegen",
            all(target_arch = "x86_64", not(feature = "arm64-codegen"))
        )),
        allow(unused_mut)
    )]
    mut comb_jit: CompiledNativeFunction,
    mut compiled_ff_codes: HashMap<usize, CompiledNativeFunction>,
    compile_tasks: Vec<NativeCompileTask<'_>>,
    task_names: &[String],
    task_bindings: NativeTaskBindings,
    force_bindings: Vec<NativeForceBinding>,
    function_jits: Vec<CompiledNativeFunction>,
    lazy_functions: usize,
    mut callee_jits: Vec<CompiledNativeFunction>,
    callee_names: Vec<String>,
    compiled_callee_indices: &[usize],
    pure_rtl_callees: &[bool],
    mut comb_chunk_jits: Vec<CompiledNativeFunction>,
    mut split_chunk_jits: Vec<CompiledNativeFunction>,
    event_callee_tasks: Vec<usize>,
    comb_unit_jits: Vec<CompiledNativeFunction>,
    mut process_jits: Vec<CompiledNativeFunction>,
    clock_alias_jits: Vec<(String, CompiledNativeFunction)>,
    lane_kernels: Option<super::super::lanes::CompiledLaneKernels>,
    outline_comb: bool,
    split_comb: bool,
    settle_called: bool,
    speculative_callees: bool,
    dual_entry_comb: bool,
    dual_entry_kernels: bool,
    scheduler_callee_arena_ceiling: usize,
) -> Result<(NativeProgramImage, Option<NativeCodegenTrace>), SimulatorError> {
    let codegen_trace = capture_trace.then(|| {
        format_native_codegen_trace(&comb_jit, &compiled_ff_codes, &compile_tasks, &process_jits)
    });
    let semantic_memory_size = layout
        .merged_total_size
        .checked_add(layout.triggered_bits_total_size)
        .expect("native semantic-memory size overflow");
    let native_memory_size = std::iter::once(comb_jit.required_state_size)
        .chain(
            function_jits
                .iter()
                .chain(&callee_jits)
                .map(|code| code.required_state_size),
        )
        .chain(
            clock_alias_jits
                .iter()
                .map(|(_, code)| code.required_state_size),
        )
        .chain(
            comb_chunk_jits
                .iter()
                .chain(&split_chunk_jits)
                .map(|code| code.required_state_size),
        )
        .chain(
            compiled_ff_codes
                .values()
                .map(|compiled| compiled.required_state_size),
        )
        .chain(
            comb_unit_jits
                .iter()
                .chain(&process_jits)
                .map(|compiled| compiled.required_state_size),
        )
        .chain(
            lane_kernels
                .iter()
                .flat_map(|kernels| kernels.functions())
                .map(|compiled| compiled.required_state_size),
        )
        .fold(semantic_memory_size, usize::max);

    let mut compiled_ff_keys = compiled_ff_codes.keys().copied().collect::<Vec<_>>();
    compiled_ff_keys.sort_unstable();

    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let (aot_pgo_generate_meta, aot_pgo_counter_bytes) =
        if matches!(pgo_config, CompilePgoConfig::AotGenerate) {
            finalize_aot_pgo_generate(
                native_memory_size,
                options,
                cancel,
                &mut comb_jit,
                &mut callee_jits,
                &mut comb_chunk_jits,
                &mut split_chunk_jits,
                &mut process_jits,
                &mut compiled_ff_codes,
                &compiled_ff_keys,
                task_names,
            )?
        } else {
            (None, 0)
        };
    #[cfg(not(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )))]
    let (aot_pgo_generate_meta, aot_pgo_counter_bytes) = {
        let _ = (cancel, pgo_config, task_names);
        (None, 0usize)
    };
    let _ = &aot_pgo_counter_bytes;

    let required_native_features = std::iter::once(comb_jit.required_native_features)
        .chain(
            function_jits
                .iter()
                .chain(&callee_jits)
                .map(|code| code.required_native_features),
        )
        .chain(
            clock_alias_jits
                .iter()
                .map(|(_, code)| code.required_native_features),
        )
        .chain(
            comb_chunk_jits
                .iter()
                .chain(&split_chunk_jits)
                .map(|code| code.required_native_features),
        )
        .chain(
            compiled_ff_codes
                .values()
                .map(|compiled| compiled.required_native_features),
        )
        .chain(
            comb_unit_jits
                .iter()
                .chain(&process_jits)
                .map(|compiled| compiled.required_native_features),
        )
        .chain(
            lane_kernels
                .iter()
                .flat_map(|kernels| kernels.functions())
                .map(|compiled| compiled.required_native_features),
        )
        .fold(0, |features, required| features | required);
    let mut packed_image = Vec::new();
    let mut code_entries = Vec::with_capacity(1 + compiled_ff_codes.len());
    let mut image_symbols = Vec::new();
    let scheduler_unit = sir
        .runtime()
        .runtime_schema
        .scheduler
        .as_ref()
        .and_then(|scheduler| scheduler.unit);
    let mut rtl_dispatch_slots: Vec<(usize, RtlDispatchTarget)> = Vec::new();
    let mut comb_chunk_slots: Vec<usize> = Vec::new();
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    let collect_pgo = matches!(pgo_config, CompilePgoConfig::OnlineCapture)
        && !capture_trace
        && !speculative_callees
        && lane_kernels.is_none();
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    let mut captured_pgo: Vec<super::super::online_pgo::CapturedPgoUnit> = Vec::new();

    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    let (comb_offset, mut native_kernel_offsets, comb_unit_offsets, process_offsets, task_offsets) =
        if let CompilePgoConfig::AotUse {
            profile,
            hot_pct,
            report,
        } = pgo_config
        {
            #[derive(Clone, Copy)]
            enum PackItem {
                Comb,
                Function(usize),
                Callee(usize),
                CombChunk(usize),
                SplitChunk(usize),
                CombUnit(usize),
                Process(usize),
                FfTask(usize),
                ClockAlias(usize),
            }

            let mut items: Vec<(PackItem, String, String, u64)> = Vec::new();
            items.push((
                PackItem::Comb,
                "eval_comb".to_string(),
                "eval_comb".to_string(),
                profile.peak_count("eval_comb"),
            ));
            for idx in 0..function_jits.len() {
                let name = format!("function[{idx}]");
                items.push((PackItem::Function(idx), name.clone(), name, 0));
            }
            for (idx, display_name) in callee_names.iter().enumerate() {
                let pgo_name = format!("scheduler_callee[{idx}]");
                let cnt = profile.peak_count(&pgo_name);
                items.push((PackItem::Callee(idx), display_name.clone(), pgo_name, cnt));
            }
            for idx in 0..comb_chunk_jits.len() {
                let name = format!("eval_comb_chunk[{idx}]");
                let cnt = profile.peak_count(&name);
                items.push((PackItem::CombChunk(idx), name.clone(), name, cnt));
            }
            for idx in 0..split_chunk_jits.len() {
                let name = format!("ff_chunk[{idx}]");
                let cnt = profile.peak_count(&name);
                items.push((PackItem::SplitChunk(idx), name.clone(), name, cnt));
            }
            for idx in 0..comb_unit_jits.len() {
                let name = format!("eval_comb_unit[{idx}]");
                items.push((PackItem::CombUnit(idx), name.clone(), name, 0));
            }
            for idx in 0..process_jits.len() {
                let name = format!("process[{idx}]");
                let cnt = profile.peak_count(&name);
                items.push((PackItem::Process(idx), name.clone(), name, cnt));
            }
            for &task_id in &compiled_ff_keys {
                let name = task_names[task_id].clone();
                let cnt = profile.peak_count(&name);
                items.push((PackItem::FfTask(task_id), name.clone(), name, cnt));
            }
            for (idx, (name, _)) in clock_alias_jits.iter().enumerate() {
                items.push((PackItem::ClockAlias(idx), name.clone(), name.clone(), 0));
            }

            // Partition steady-state hot functions (>= 0.1% of the design's
            // peak block count, or any executed function on tiny runs) ahead of
            // one-shot reset/init and never-executed functions so reset code
            // neither bloats the hot code region nor wastes 4 KiB L1i coloring
            // padding.
            let max_peak = items.iter().map(|it| it.3).max().unwrap_or(0);
            let is_hot_func =
                |cnt: u64| cnt > 0 && (max_peak < 100 || cnt.saturating_mul(1000) >= max_peak);

            let mut hot_indices: Vec<usize> = items
                .iter()
                .enumerate()
                .filter_map(|(i, &(_, _, _, cnt))| is_hot_func(cnt).then_some(i))
                .collect();
            hot_indices.sort_by_key(|&i| (std::cmp::Reverse(items[i].3), i));
            let cold_indices: Vec<usize> = items
                .iter()
                .enumerate()
                .filter_map(|(i, &(_, _, _, cnt))| (!is_hot_func(cnt)).then_some(i))
                .collect();

            let mut offsets = vec![0usize; items.len()];
            let mut hot_cursor = 0usize;
            let mut report_stats: Vec<(String, celox_backend_x86::native::pgo::PgoEmitStats)> =
                Vec::new();

            let lookup_code = |item: PackItem| -> &CompiledNativeFunction {
                match item {
                    PackItem::Comb => &comb_jit,
                    PackItem::Function(i) => &function_jits[i],
                    PackItem::Callee(i) => &callee_jits[i],
                    PackItem::CombChunk(i) => &comb_chunk_jits[i],
                    PackItem::SplitChunk(i) => &split_chunk_jits[i],
                    PackItem::CombUnit(i) => &comb_unit_jits[i],
                    PackItem::Process(i) => &process_jits[i],
                    PackItem::FfTask(id) => &compiled_ff_codes[&id],
                    PackItem::ClockAlias(i) => &clock_alias_jits[i].1,
                }
            };

            for &idx in &hot_indices {
                let (item, ref display_name, ref pgo_name, _) = items[idx];
                let compiled = lookup_code(item);
                let first_symbol = image_symbols.len();
                let off = append_native_code_colored(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    display_name.clone(),
                    compiled,
                    &mut hot_cursor,
                )?;
                if let PackItem::Process(proc_idx) = item
                    && scheduler_unit == Some(proc_idx)
                    && options.x86_options.diagnostics.perf_map
                {
                    name_scheduler_blocks(
                        &mut image_symbols[first_symbol..],
                        &sir.scheduler_block_roles,
                    );
                }
                if report && let Some(stats) = compiled.aot_pgo_stats {
                    report_stats.push((pgo_name.clone(), stats));
                }
                offsets[idx] = off;
            }
            if !hot_indices.is_empty() && !cold_indices.is_empty() {
                let barrier_end = packed_image.len().next_multiple_of(64);
                packed_image.resize(barrier_end, 0xCC);
            }
            for &idx in &cold_indices {
                let (item, ref display_name, _, _) = items[idx];
                let compiled = lookup_code(item);
                let first_symbol = image_symbols.len();
                let off = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    display_name.clone(),
                    compiled,
                )?;
                if let PackItem::Process(proc_idx) = item
                    && scheduler_unit == Some(proc_idx)
                    && options.x86_options.diagnostics.perf_map
                {
                    name_scheduler_blocks(
                        &mut image_symbols[first_symbol..],
                        &sir.scheduler_block_roles,
                    );
                }
                offsets[idx] = off;
            }
            if report {
                super::super::online_pgo::aot::print_aot_report(
                    hot_pct,
                    items.len(),
                    &report_stats,
                );
            }

            let mut cursor = 0usize;
            let comb_offset = offsets[cursor];
            cursor += 1;

            let mut native_kernel_offsets =
                Vec::with_capacity(function_jits.len() + lazy_functions + 1);
            native_kernel_offsets.resize(lazy_functions, LAZY_FUNCTION_OFFSET);
            for _ in 0..function_jits.len() {
                native_kernel_offsets.push(offsets[cursor]);
                cursor += 1;
            }
            for &orig_callee_idx in compiled_callee_indices {
                let kernel_slot = native_kernel_offsets.len();
                native_kernel_offsets.push(offsets[cursor]);
                cursor += 1;
                if pure_rtl_callees[orig_callee_idx] {
                    rtl_dispatch_slots.push((
                        kernel_slot,
                        RtlDispatchTarget::SchedulerCallee(orig_callee_idx),
                    ));
                }
            }
            if outline_comb || split_comb || settle_called {
                let kernel_slot = native_kernel_offsets.len();
                let comb_callee_offset = if dual_entry_comb {
                    comb_offset + comb_jit.region_entry_offset.unwrap_or(0)
                } else {
                    comb_offset
                };
                native_kernel_offsets.push(comb_callee_offset);
                if !split_comb && speculative_callees {
                    rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::Comb));
                }
            }
            for index in 0..comb_chunk_jits.len() {
                let kernel_slot = native_kernel_offsets.len();
                native_kernel_offsets.push(offsets[cursor]);
                cursor += 1;
                if speculative_callees {
                    rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::CombChunk(index)));
                    comb_chunk_slots.push(kernel_slot);
                }
            }
            for _ in 0..split_chunk_jits.len() {
                native_kernel_offsets.push(offsets[cursor]);
                cursor += 1;
            }
            let mut comb_unit_offsets = Vec::with_capacity(comb_unit_jits.len());
            for _ in 0..comb_unit_jits.len() {
                comb_unit_offsets.push(offsets[cursor]);
                cursor += 1;
            }
            let mut process_offsets = Vec::with_capacity(process_jits.len());
            for _ in 0..process_jits.len() {
                process_offsets.push(offsets[cursor]);
                cursor += 1;
            }
            let mut task_offsets = HashMap::default();
            for &task_id in &compiled_ff_keys {
                task_offsets.insert(task_id, offsets[cursor]);
                cursor += 1;
            }
            (
                comb_offset,
                native_kernel_offsets,
                comb_unit_offsets,
                process_offsets,
                task_offsets,
            )
        } else {
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            let mut record_pgo =
                |name: String, offset: usize, compiled: &mut CompiledNativeFunction| {
                    if collect_pgo && let Some(func) = compiled.pgo.take() {
                        captured_pgo.push(super::super::online_pgo::CapturedPgoUnit {
                            name,
                            offset,
                            region_entry_offset: compiled.region_entry_offset,
                            func,
                        });
                    }
                };
            let comb_offset = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                "eval_comb".into(),
                &comb_jit,
            )?;
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            record_pgo("eval_comb".into(), comb_offset, &mut comb_jit);
            // The function units' slots come first, then the generated kernels'.
            let mut native_kernel_offsets =
                Vec::with_capacity(function_jits.len() + lazy_functions + 1);
            native_kernel_offsets.resize(lazy_functions, LAZY_FUNCTION_OFFSET);
            for (index, code) in function_jits.iter().enumerate() {
                native_kernel_offsets.push(append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    format!("function[{index}]"),
                    code,
                )?);
            }
            for ((name, code), &orig_callee_idx) in callee_names
                .into_iter()
                .zip(&mut callee_jits)
                .zip(compiled_callee_indices)
            {
                let kernel_slot = native_kernel_offsets.len();
                let callee_off = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    code,
                )?;
                native_kernel_offsets.push(callee_off);
                #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
                record_pgo(name, callee_off, code);
                if pure_rtl_callees[orig_callee_idx] {
                    rtl_dispatch_slots.push((
                        kernel_slot,
                        RtlDispatchTarget::SchedulerCallee(orig_callee_idx),
                    ));
                }
            }
            if outline_comb || split_comb || settle_called {
                let kernel_slot = native_kernel_offsets.len();
                let comb_callee_offset = if dual_entry_comb {
                    comb_offset + comb_jit.region_entry_offset.unwrap_or(0)
                } else {
                    comb_offset
                };
                native_kernel_offsets.push(comb_callee_offset);
                if !split_comb && speculative_callees {
                    rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::Comb));
                }
            }
            for (index, code) in comb_chunk_jits.iter_mut().enumerate() {
                let kernel_slot = native_kernel_offsets.len();
                let name = format!("eval_comb_chunk[{index}]");
                let chunk_off = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    code,
                )?;
                native_kernel_offsets.push(chunk_off);
                #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
                record_pgo(name, chunk_off, code);
                if speculative_callees {
                    rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::CombChunk(index)));
                    comb_chunk_slots.push(kernel_slot);
                }
            }
            // The chunks of split FF tasks, at the slots `compile_ff_task` calls.
            for (index, code) in split_chunk_jits.iter_mut().enumerate() {
                let name = format!("ff_chunk[{index}]");
                let chunk_off = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    code,
                )?;
                native_kernel_offsets.push(chunk_off);
                #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
                record_pgo(name, chunk_off, code);
            }
            let mut comb_unit_offsets = Vec::with_capacity(comb_unit_jits.len());
            for (index, compiled) in comb_unit_jits.iter().enumerate() {
                comb_unit_offsets.push(append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    format!("eval_comb_unit[{index}]"),
                    compiled,
                )?);
            }
            let mut process_offsets = Vec::with_capacity(process_jits.len());
            for (index, compiled) in process_jits.iter_mut().enumerate() {
                let first_symbol = image_symbols.len();
                let name = format!("process[{index}]");
                let proc_off = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    compiled,
                )?;
                process_offsets.push(proc_off);
                #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
                record_pgo(name, proc_off, compiled);
                // The names only matter to a perf map (`CELOX_PERF_MAP`).
                if scheduler_unit == Some(index) && options.x86_options.diagnostics.perf_map {
                    name_scheduler_blocks(
                        &mut image_symbols[first_symbol..],
                        &sir.scheduler_block_roles,
                    );
                }
            }
            let mut task_offsets = HashMap::default();
            for &task_id in &compiled_ff_keys {
                let name = task_names[task_id].clone();
                let compiled = compiled_ff_codes
                    .get_mut(&task_id)
                    .expect("compiled FF task");
                let offset = append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    compiled,
                )?;
                #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
                record_pgo(name, offset, compiled);
                task_offsets.insert(task_id, offset);
            }
            for (name, compiled) in &clock_alias_jits {
                append_native_code(
                    &mut packed_image,
                    &mut code_entries,
                    &mut image_symbols,
                    name.clone(),
                    compiled,
                )?;
            }
            (
                comb_offset,
                native_kernel_offsets,
                comb_unit_offsets,
                process_offsets,
                task_offsets,
            )
        };
    #[cfg(not(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    )))]
    let (comb_offset, mut native_kernel_offsets, comb_unit_offsets, process_offsets, task_offsets) = {
        let comb_offset = append_native_code(
            &mut packed_image,
            &mut code_entries,
            &mut image_symbols,
            "eval_comb".into(),
            &comb_jit,
        )?;
        let mut native_kernel_offsets =
            Vec::with_capacity(function_jits.len() + lazy_functions + 1);
        native_kernel_offsets.resize(lazy_functions, LAZY_FUNCTION_OFFSET);
        for (index, code) in function_jits.iter().enumerate() {
            native_kernel_offsets.push(append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                format!("function[{index}]"),
                code,
            )?);
        }
        for ((name, code), &orig_callee_idx) in callee_names
            .into_iter()
            .zip(&mut callee_jits)
            .zip(compiled_callee_indices)
        {
            let kernel_slot = native_kernel_offsets.len();
            let callee_off = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name,
                code,
            )?;
            native_kernel_offsets.push(callee_off);
            if pure_rtl_callees[orig_callee_idx] {
                rtl_dispatch_slots.push((
                    kernel_slot,
                    RtlDispatchTarget::SchedulerCallee(orig_callee_idx),
                ));
            }
        }
        if outline_comb || split_comb || settle_called {
            let kernel_slot = native_kernel_offsets.len();
            let comb_callee_offset = if dual_entry_comb {
                comb_offset + comb_jit.region_entry_offset.unwrap_or(0)
            } else {
                comb_offset
            };
            native_kernel_offsets.push(comb_callee_offset);
            if !split_comb && speculative_callees {
                rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::Comb));
            }
        }
        for (index, code) in comb_chunk_jits.iter_mut().enumerate() {
            let kernel_slot = native_kernel_offsets.len();
            let name = format!("eval_comb_chunk[{index}]");
            let chunk_off = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name,
                code,
            )?;
            native_kernel_offsets.push(chunk_off);
            if speculative_callees {
                rtl_dispatch_slots.push((kernel_slot, RtlDispatchTarget::CombChunk(index)));
                comb_chunk_slots.push(kernel_slot);
            }
        }
        for (index, code) in split_chunk_jits.iter_mut().enumerate() {
            let name = format!("ff_chunk[{index}]");
            let chunk_off = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name,
                code,
            )?;
            native_kernel_offsets.push(chunk_off);
        }
        let mut comb_unit_offsets = Vec::with_capacity(comb_unit_jits.len());
        for (index, compiled) in comb_unit_jits.iter().enumerate() {
            comb_unit_offsets.push(append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                format!("eval_comb_unit[{index}]"),
                compiled,
            )?);
        }
        let mut process_offsets = Vec::with_capacity(process_jits.len());
        for (index, compiled) in process_jits.iter_mut().enumerate() {
            let first_symbol = image_symbols.len();
            let name = format!("process[{index}]");
            let proc_off = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name,
                compiled,
            )?;
            process_offsets.push(proc_off);
            if scheduler_unit == Some(index) && options.x86_options.diagnostics.perf_map {
                name_scheduler_blocks(
                    &mut image_symbols[first_symbol..],
                    &sir.scheduler_block_roles,
                );
            }
        }
        let mut task_offsets = HashMap::default();
        for &task_id in &compiled_ff_keys {
            let name = task_names[task_id].clone();
            let compiled = compiled_ff_codes
                .get_mut(&task_id)
                .expect("compiled FF task");
            let offset = append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name,
                compiled,
            )?;
            task_offsets.insert(task_id, offset);
        }
        for (name, compiled) in &clock_alias_jits {
            append_native_code(
                &mut packed_image,
                &mut code_entries,
                &mut image_symbols,
                name.clone(),
                compiled,
            )?;
        }
        (
            comb_offset,
            native_kernel_offsets,
            comb_unit_offsets,
            process_offsets,
            task_offsets,
        )
    };
    let event_callee_first_slot = native_kernel_offsets.len();
    for task_id in &event_callee_tasks {
        let callee_offset = if dual_entry_kernels {
            task_offsets[task_id] + compiled_ff_codes[task_id].region_entry_offset.unwrap_or(0)
        } else {
            task_offsets[task_id]
        };
        native_kernel_offsets.push(callee_offset);
    }
    let lane_image = lane_kernels
        .map(|kernels| kernels.pack(&mut packed_image, &mut code_entries, &mut image_symbols))
        .transpose()?;
    let NativeEventBindings {
        event_map,
        eval_only_event_map,
        apply_event_map,
        id_to_addr,
        id_to_event,
    } = bind_native_events(sir, &task_bindings, &task_offsets)?;
    if speculative_callees {
        for (i, &task_id) in event_callee_tasks.iter().enumerate() {
            let offset = task_offsets[&task_id];
            if let Some(ev) = id_to_event.iter().find(|ev| ev.func_offset == offset) {
                rtl_dispatch_slots.push((
                    event_callee_first_slot + i,
                    RtlDispatchTarget::EventTransition(ev.id),
                ));
            }
        }
    }
    let four_state_inits = four_state_init_regions(layout, options);
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    let (pgo_archive, pgo_counter_bytes, pgo_in_memory) = if aot_pgo_generate_meta.is_some() {
        (None, aot_pgo_counter_bytes, None)
    } else if let Some(program) = super::super::online_pgo::build_pgo_program(
        captured_pgo,
        scheduler_unit,
        comb_offset,
        &process_offsets,
        &id_to_event,
        &eval_only_event_map,
        &apply_event_map,
        &native_kernel_offsets,
    ) {
        let counter_bytes = program.total_counters.saturating_mul(4);
        let archive = super::super::online_pgo::encode_pgo_program(&program);
        (archive, counter_bytes, Some(Arc::new(program)))
    } else {
        (None, 0, None)
    };
    #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
    let (pgo_archive, pgo_counter_bytes) = if aot_pgo_generate_meta.is_some() {
        (None, aot_pgo_counter_bytes)
    } else {
        (None, 0)
    };

    Ok((
        NativeProgramImage {
            code: packed_image.into(),
            code_entries,
            symbols: image_symbols,
            comb_offset,
            comb_unit_offsets,
            process_offsets,
            required_native_features,
            event_map,
            eval_only_event_map,
            apply_event_map,
            id_to_addr,
            id_to_event,
            reflection: sir.runtime().build_design_reflection(layout),
            design: sir.runtime().design.clone(),
            testbench: sir.runtime().testbench.clone(),
            runtime_schema: native_runtime_schema(sir, force_bindings, native_kernel_offsets),
            layout: layout.clone(),
            native_memory_size,
            options: NativeRuntimeOptions {
                four_state: options.four_state,
                native_tick_loop: options.x86_options.native_tick_loop,
                native_force_support: options.native_force_support,
                perf_map: options.x86_options.diagnostics.perf_map,
                kernel_selection: crate::backend::lanes::kernel_selection(options),
            },
            four_state_inits,
            lanes: lane_image,
            pgo_archive,
            pgo_counter_bytes,
            aot_pgo_generate_meta,
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            pgo_in_memory,
            rtl_dispatch_slots,
            comb_chunk_slots,
            scheduler_callee_arena_ceiling,
        },
        codegen_trace,
    ))
}

/// Semantic event identities bound to image-relative function offsets.
struct NativeEventBindings {
    event_map: HashMap<AbsoluteAddr, NativeEventImageRef>,
    eval_only_event_map: HashMap<AbsoluteAddr, NativeEventImageRef>,
    apply_event_map: HashMap<AbsoluteAddr, NativeEventImageRef>,
    id_to_addr: Vec<AbsoluteAddr>,
    id_to_event: Vec<NativeEventImageRef>,
}

fn bind_native_events(
    sir: &LaidOutProgram,
    task_bindings: &NativeTaskBindings,
    task_offsets: &HashMap<usize, usize>,
) -> Result<NativeEventBindings, SimulatorError> {
    // Bind semantic event identities to image-relative function offsets. The
    // precompiled runtime turns these into process-local pointers after it has
    // copied the image into executable memory.
    let (mut addr_to_id, mut id_to_addr) = crate::backend::event_ids(sir);
    let mut next_id = id_to_addr.len();
    let mut id_to_event = Vec::new();
    let mut event_map = HashMap::default();
    let mut eval_only_event_map = HashMap::default();
    let mut apply_event_map = HashMap::default();
    let compile_ff_group = |entry: celox_sir::UpdateEntry,
                            label: &'static str,
                            event_map_out: &mut HashMap<AbsoluteAddr, NativeEventImageRef>,
                            addr_to_id: &mut HashMap<AbsoluteAddr, usize>,
                            compiled_ff_cache: &HashMap<usize, usize>,
                            comb_apply_label: Option<&'static str>,
                            next_id: &mut usize,
                            id_to_addr: &mut Vec<AbsoluteAddr>,
                            id_to_event: &mut Vec<NativeEventImageRef>|
     -> Result<(), SimulatorError> {
        for (addr, _) in sir.sir.updates.groups(entry) {
            let canonical = sir.design.events.canonical(*addr);
            if let Some(&event) = event_map_out.get(&canonical) {
                event_map_out.insert(*addr, event);
                continue;
            }

            let task_id = task_bindings[&(label, *addr)];
            let func_offset = compiled_ff_cache[&task_id];
            let comb_apply_offset = comb_apply_label.and_then(|label| {
                let task_id = task_bindings.get(&(label, *addr))?;
                Some(compiled_ff_cache[task_id])
            });

            let (id, is_new_id) = if let Some(&id) = addr_to_id.get(&canonical) {
                (id, false)
            } else {
                let id = *next_id;
                *next_id += 1;
                addr_to_id.insert(canonical, id);
                id_to_addr.push(canonical);
                (id, true)
            };

            let event = NativeEventImageRef {
                func_offset,
                comb_apply_offset,
                addr: canonical,
                id,
            };
            event_map_out.insert(canonical, event);
            if *addr != canonical {
                event_map_out.insert(*addr, event);
            }
            if is_new_id {
                id_to_event.push(event);
            }
        }
        Ok(())
    };

    compile_ff_group(
        celox_sir::UpdateEntry::Transition,
        "eval_apply_ff",
        &mut event_map,
        &mut addr_to_id,
        task_offsets,
        Some("eval_comb_apply_ff"),
        &mut next_id,
        &mut id_to_addr,
        &mut id_to_event,
    )?;
    compile_ff_group(
        celox_sir::UpdateEntry::Sample,
        "eval_only_ff",
        &mut eval_only_event_map,
        &mut addr_to_id,
        task_offsets,
        None,
        &mut next_id,
        &mut id_to_addr,
        &mut id_to_event,
    )?;
    compile_ff_group(
        celox_sir::UpdateEntry::Publish,
        "apply_ff",
        &mut apply_event_map,
        &mut addr_to_id,
        task_offsets,
        None,
        &mut next_id,
        &mut id_to_addr,
        &mut id_to_event,
    )?;
    id_to_event = id_to_addr
        .iter()
        .map(|address| {
            event_map
                .get(address)
                .or_else(|| eval_only_event_map.get(address))
                .or_else(|| apply_event_map.get(address))
                .copied()
                .expect("every scheduled event address resolves to an event")
        })
        .collect();
    Ok(NativeEventBindings {
        event_map,
        eval_only_event_map,
        apply_event_map,
        id_to_addr,
        id_to_event,
    })
}

/// Offset and size of every four-state region to initialize to X.
fn four_state_init_regions(
    layout: &MemoryLayout,
    options: &SimulatorOptions,
) -> Vec<(usize, usize)> {
    // Pre-compute 4-state initialization regions
    let mut four_state_inits = Vec::new();
    if options.four_state {
        for (addr, &offset) in &layout.offsets {
            let is_4state = layout.is_4states.get(addr).copied().unwrap_or(false);
            if is_4state {
                let allocated_size = layout.plane_size(addr);
                four_state_inits.push((offset, allocated_size));
            }
        }
        for (addr, &rel_offset) in &layout.working_offsets {
            let offset = layout.working_base_offset + rel_offset;
            let is_4state = layout.is_4states.get(addr).copied().unwrap_or(false);
            if is_4state {
                let allocated_size = layout.plane_size(addr);
                four_state_inits.push((offset, allocated_size));
            }
        }
    }
    four_state_inits
}

/// The runtime schema of the image: the program's, with the force bindings
/// and the kernel offsets of this compile.
fn native_runtime_schema(
    sir: &LaidOutProgram,
    force_bindings: Vec<NativeForceBinding>,
    native_kernel_offsets: Vec<usize>,
) -> NativeRuntimeSchema {
    NativeRuntimeSchema {
        force_bindings,
        runtime_errors: sir.runtime().runtime_schema.runtime_errors.clone(),
        runtime_event_sites: sir.runtime().runtime_schema.runtime_event_sites.clone(),
        extern_functions: sir.runtime().runtime_schema.extern_functions.clone(),
        native_kernel_offsets,
        comb_observers: sir.runtime().runtime_schema.comb_observers.clone(),
        testbench_read_roots: sir.runtime().runtime_schema.testbench_read_roots.clone(),
        rtl_writes: sir.runtime().runtime_schema.rtl_writes.clone(),
        rtl_accesses: sir.runtime().rtl_accesses.iter().copied().collect(),
        persistent_comb_state: sir
            .runtime()
            .runtime_schema
            .persistent_comb_state
            .iter()
            .copied()
            .collect(),
        comb_writes: sir
            .runtime()
            .runtime_schema
            .comb_writes
            .iter()
            .copied()
            .collect(),
        dead_store_policy: sir.runtime().runtime_schema.dead_store_policy,
        live_signals: sir
            .runtime()
            .runtime_schema
            .live_signals
            .iter()
            .copied()
            .collect(),
        processes: sir.runtime().runtime_schema.processes.clone(),
        process_origins: sir.runtime().runtime_schema.process_origins.clone(),
        process_frames: sir.runtime().runtime_schema.process_frames.clone(),
        process_call_resumes: sir.runtime().runtime_schema.process_call_resumes.clone(),
        function_frames: sir.runtime().runtime_schema.function_frames.clone(),
        watches: sir.runtime().runtime_schema.watches.clone(),
        occurrence_probes: sir.runtime().runtime_schema.occurrence_probes.clone(),
        wait_sites: sir.runtime().runtime_schema.wait_sites.clone(),
        nba_sites: sir.runtime().runtime_schema.nba_sites.clone(),
        host_request_sites: sir.runtime().runtime_schema.host_request_sites.clone(),
        declaration_startup: sir.runtime().runtime_schema.declaration_startup.clone(),
        active_commits: sir.runtime().runtime_schema.active_commits.clone(),
        halt_domains: sir.runtime().runtime_schema.halt_domains.clone(),
        time_slots: sir.runtime().runtime_schema.time_slots.clone(),
        sample_shadows: sir.runtime().runtime_schema.sample_shadows.clone(),
        initial_copies: sir.runtime().runtime_schema.initial_copies.clone(),
        scheduler: sir.runtime().runtime_schema.scheduler.clone(),
        derived_edges: sir.runtime().runtime_schema.derived_edges.clone(),
        activation_sites: sir.runtime().activation_sites.clone(),
        scheduler_plan: sir.runtime().scheduler_plan.clone(),
    }
}

#[cfg(test)]
mod settle_callee_tests {
    use super::*;
    use celox_design::{
        InstanceId, STABLE_REGION, StateAddr as AbsoluteAddr, StateObjectId, WORKING_REGION,
    };
    use celox_sir::{
        BasicBlock, BlockId, SIRInstruction, SIROffset, SIRTerminator,
        native_memory::NativeMemoryOp,
    };

    fn unit(id: usize, bytes: usize, shadow: bool) -> ExecutionUnit<RegionedAbsoluteAddr> {
        let entry = BlockId(id);
        let mut instructions = vec![SIRInstruction::ExternCall {
            dst: None,
            func: NativeMemoryOp::state_store(bytes).unwrap().function(),
            args: Vec::new(),
        }];
        if shadow {
            let addr = AbsoluteAddr {
                instance_id: InstanceId(0),
                var_id: StateObjectId(0),
            };
            instructions.push(SIRInstruction::Commit(
                RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, addr),
                RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, addr),
                SIROffset::Static(0),
                8,
                Vec::new(),
            ));
        }
        let block = BasicBlock {
            id: entry,
            params: Vec::new(),
            instructions,
            terminator: SIRTerminator::Return,
        };
        ExecutionUnit {
            entry_block_id: entry,
            blocks: [(entry, block)].into_iter().collect(),
            register_map: Default::default(),
        }
    }

    #[test]
    fn settle_callee_slots_match_exact_and_shadow_free_units() {
        let observe = [unit(0, 2, true), unit(0, 4, true), unit(0, 2, false)];
        let callees = [
            unit(0, 4, false),
            unit(0, 2, false),
            unit(0, 2, true),
            unit(0, 8, false),
            unit(1, 2, true),
        ];
        assert_eq!(
            settle_callee_slots(&observe, &callees, true, false),
            [Some(2), Some(1), Some(1), None, None]
        );
        assert_eq!(
            settle_callee_slots(&observe[..1], &callees, false, false),
            [None, Some(0), Some(0), None, None]
        );
        assert_eq!(
            settle_callee_slots(&observe, &callees, false, false),
            [None; 5]
        );
        assert_eq!(settle_callee_slots(&[], &callees, true, false), [None; 5]);
        assert!(settle_callee_slots(&observe, &[], true, false).is_empty());
    }
}

#[cfg(test)]
mod block_name_tests {
    use super::*;

    #[test]
    fn scheduler_blocks_take_the_narrowest_role_holding_them() {
        let symbol = |name: &str| NativeCodeSymbol {
            offset: 0,
            size: 1,
            name: name.into(),
        };
        let mut symbols = vec![
            symbol("process[3].process[3].prologue"),
            symbol("process[3].process[3].bb4"),
            symbol("process[3].process[3].bb12"),
            symbol("process[3].process[3].bb40"),
        ];
        let roles = vec![
            (0, 20, "scheduler: domain waves".to_string()),
            (10, 15, "domain clk eval_only".to_string()),
        ];
        name_scheduler_blocks(&mut symbols, &roles);
        let names: Vec<_> = symbols.iter().map(|symbol| symbol.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "process[3].process[3].prologue",
                "process[3].process[3].bb4 scheduler: domain waves",
                "process[3].process[3].bb12 domain clk eval_only",
                "process[3].process[3].bb40",
            ]
        );
    }
}
