//! Bind analyzed integral signals and processes directly to the interpreter.

use super::*;
use celox_frontend_core::{
    VariableInfo,
    direct::{Expr, ForceControl as Force, Interpretation, Op, Plan, Stmt},
};
use sv::ir::{CombProcessKind, Expr as SourceExpr, Stmt as SourceStmt};

pub(super) mod access;
mod arrays;
mod calls;
pub(super) use calls::{Arguments, CopySlot, DeferredOutput};
mod cases;
mod containers;
mod coverage;
mod forces;
pub(super) use forces::bind_forces;
mod functions;
mod history;
mod nets;
pub(super) use nets::join_references;
mod objects;
mod real;
pub(super) mod stateful;
mod streams;
mod strings;

#[derive(Default)]
pub(super) struct Diagnostics {
    pub staged: bool,
    pub error: Option<sv::AnalyzerError>,
    pub failure: Option<String>,
    pub warnings: Vec<crate::warning::PendingWarning>,
}

/// Each continuous driver, including a child output actual, must expose
/// independent stores before the planner groups the parts of each bus.
pub(super) fn push_continuous(comb: &mut Vec<Stmt>, stmt: Stmt) {
    match stmt {
        Stmt::Parallel(parts) if access::independent_parts(&parts) => comb.extend(parts),
        stmt => comb.push(stmt),
    }
}

#[cfg(test)]
pub(super) fn lower(
    module: &sv::ir::Module,
    four_state: bool,
    mode: Interpretation,
) -> Option<Plan> {
    // Exercise the strict policy in structural coverage tests.
    lower_flat(module, four_state, mode, false, &mut Diagnostics::default())
}

pub(super) fn lower_flat(
    module: &sv::ir::Module,
    four_state: bool,
    mode: Interpretation,
    allow_inferred_latches: bool,
    diagnostic: &mut Diagnostics,
) -> Option<Plan> {
    // Virtual handles need the elaborated instance identities. Ref
    // ports require hierarchy validation even on a single module.
    if !module.interface_handles().is_empty()
        || module.ports().iter().any(|p| {
            matches!(
                p.direction(),
                sv::ir::PortDirection::Ref | sv::ir::PortDirection::Inout
            )
        })
    {
        return None;
    }
    let mut plan = lower_with(
        module,
        four_state,
        mode,
        allow_inferred_latches,
        SharedAlways::default(),
        &HashMap::default(),
        &[],
        &[],
        ff::shared_tasks(module).dump_ports,
        None,
        || Some(HashSet::default()),
        &HashMap::default(),
        diagnostic,
        None,
        |_, _, _| Some(()),
    )?;
    if !plan.report_homes.is_empty() {
        plan.bind_host_scopes(&Default::default())?;
    }
    Some(plan)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_with<'a>(
    module: &sv::ir::Module,
    four_state: bool,
    mode: Interpretation,
    allow_inferred_latches: bool,
    shared: SharedAlways<'_>,
    foreign_writes: &HashMap<String, hierarchy::ForeignWrites>,
    alias_partitions: &[ref_ports::AliasPartition],
    shared_properties: &[u32],
    dump_ports: bool,
    nets: Option<&NetModule<ModuleId>>,
    inout_nets: impl FnOnce() -> Option<HashSet<&'a str>>,
    reflected: &HashMap<String, sv::InterfaceMemberPath>,
    diagnostic: &mut Diagnostics,
    mut recording: Option<staging::Recording<'_>>,
    connections: impl FnOnce(
        &mut Context<'_>,
        &mut Plan,
        Option<&mut staging::Identities>,
    ) -> Option<()>,
) -> Option<Plan> {
    if module
        .locals()
        .iter()
        .any(|local| !supported_type(&local.r#type))
        || module.ports().iter().any(|port| {
            use sv::ast::NetResolution::*;
            use sv::ir::PortDirection::*;
            if !port.tran_links().is_empty() {
                return true;
            }
            let driver = port.direction() == Inout
                && (nets.is_some()
                    || port.is_net() && port.net_resolution() == Wire && !port.is_interconnect());
            let resolved = port.direction() == Output && matches!(port.net_resolution(), And | Or)
                || nets.is_some()
                    && (port.is_interconnect()
                        || driver && matches!(port.net_resolution(), And | Or)
                        || port.direction() == Output && port.is_unresolved_net());
            !(driver || matches!(port.direction(), Input | Output | Ref))
                || !supported_type(port.r#type())
                || port.is_const() && port.direction() != Ref
                || port.is_net() && port.net_resolution() != Wire && !resolved
        })
        || module.signals().iter().any(|signal| {
            !supported_type(signal.r#type())
                || signal.is_net()
                    && !matches!(
                        signal.net_resolution(),
                        sv::ast::NetResolution::Wire
                            | sv::ast::NetResolution::And
                            | sv::ast::NetResolution::Or
                    )
                    && signal.net_resolution() != sv::ast::NetResolution::Single
                    && !(signal.is_interconnect() && nets.is_some())
        })
    {
        return None;
    }
    // Direct plans need the same history writers as symbolic lowering.
    // Insert them before declaring the signals and classifying event waits.
    let (prepared, clocked) = match clocked_values::prepare(std::borrow::Cow::Borrowed(module)) {
        Ok(prepared) => prepared,
        Err(error) => {
            diagnostic.error = Some(error);
            return None;
        }
    };
    let module = prepared.as_ref();
    let constants = module_constants_with_overrides(module, &[]);
    let parameters = module_parameter_types(module);
    if module.initial_processes().iter().any(scheduled_comb)
        && let Err(error) = validate_scheduled_comb_drivers(
            module,
            &ModuleDrivers::new(module, &constants, &parameters),
        )
    {
        diagnostic.error = Some(error);
        return None;
    }
    let mut warnings = Vec::new();
    // Two wildcard blocks can write the same loop variable. Preserve
    // Active-region rearming and the explicit temporary compatibility mode.
    let shared_module = (mode == Interpretation::Timed
        && module
            .comb_processes()
            .iter()
            .filter(|p| p.kind() == CombProcessKind::AlwaysStar)
            .nth(1)
            .is_some())
    .then(|| {
        share_always_variables(
            module,
            &constants,
            &parameters,
            four_state,
            shared,
            &mut warnings,
        )
    })
    .flatten();
    let module = shared_module.as_ref().map_or(module, |(module, _)| module);
    // Allocate source IDs once per module body. Both backends apply
    // interconnect types and extend this prefix in their private copies.
    let mut declare = || {
        let mut declarations = declare_variables(
            module,
            &constants,
            &parameters,
            reflected,
            DeclarationMode::Direct,
            &mut warnings,
        )
        .ok()?;
        procedural::register_locals(
            module,
            &mut declarations.variables,
            &mut declarations.name_to_id,
            &mut declarations.next_id,
            &constants,
            &parameters,
        )
        .ok()?;
        Some(declarations)
    };
    let mut declarations = match &mut recording {
        Some(record) => record.declare(declare)?,
        None => declare()?,
    };
    // Port expressions and declared ranges must see the width and signing
    // obtained from the entire connected hierarchy before sizing begins.
    if let Some(nets) = nets {
        for name in &nets.interconnect_names {
            let id = *declarations.name_to_id.get(name)?;
            let resolved = nets.variables.get(nets.signal_names.get(name)?)?;
            resize_initials(id, resolved.width, &mut declarations.initial_memory_values);
            declarations.variables.insert(id, resolved.clone());
        }
    }
    // Retain the unique name for locals that shadow module declarations
    // or are themselves hierarchical targets (e.g. a static function
    // result). Both host lookup and reference binding use these paths.
    for local in module.locals() {
        let id = declarations.name_to_id.get(&local.name)?;
        if declarations.name_to_id.contains_key(&local.source_name)
            || shared.foreign_references.contains(&local.name)
        {
            declarations.variables.get_mut(id)?.path = vec![local.name.clone()];
        }
    }
    // Static level lists can run during RTL settle if their events cover
    // the inputs to the body. A guarded draw also needs the declaration
    // baseline before time-zero initial blocks can change a child input.
    let rtl = mode == Interpretation::Rtl;
    let forces = forces::collect(&declarations.variables)?;
    // Resolve ref formals to declaration slots once. Keep the distinct
    // bindings of each specialization, including unaliased instances.
    let aliases: Vec<stateful::Aliases> = alias_partitions
        .iter()
        .map(|groups| {
            groups
                .iter()
                .map(|group| {
                    group
                        .iter()
                        .filter_map(|name| declarations.name_to_id.get(name))
                        .map(|id| id.0 as usize)
                        .collect::<Vec<_>>()
                })
                .filter(|g| g.len() > 1)
                .collect()
        })
        .collect();
    // A partial procedural driver retains the forced value after release
    // until its next activation, including its first time-zero activation.
    let mut holders = HashSet::default();
    let mut activation_checks = HashMap::default();
    if !rtl && (forces.values().any(Force::needs_activation) || !aliases.is_empty()) {
        let tables = procedural::ModuleTables::new(module, SharedAlways::default());
        let pm = procedural::ProcModule::new(
            module,
            &tables,
            &mut declarations.variables,
            &mut declarations.name_to_id,
            &constants,
            &parameters,
            four_state,
            &mut warnings,
        );
        for p in module.comb_processes() {
            if !matches!(
                p.kind(),
                CombProcessKind::AlwaysComb | CombProcessKind::AlwaysLatch
            ) {
                continue;
            }
            let written: HashSet<_> = pm
                .written_names(p.body())
                .iter()
                .filter_map(|name| pm.id(name))
                .map(|id| id.0 as usize)
                .collect();
            if written
                .iter()
                .any(|i| forces.get(i).is_some_and(Force::needs_activation))
            {
                holders.insert(p.process_id());
            } else if !aliases.is_empty() {
                // A read through another formal can see this procedure's
                // own previous value. Sample it once per input event, even
                // when the other instance writes a disjoint slice.
                let reads = pm.comb_reads(p);
                if aliases.iter().flatten().any(|group| {
                    group.iter().any(|i| written.contains(i))
                        && group.iter().any(|i| {
                            !written.contains(i) && reads.iter().any(|r| r.id.0 as usize == *i)
                        })
                }) {
                    if p.kind() == CombProcessKind::AlwaysComb {
                        activation_checks.insert(p.process_id(), (p.site().cloned(), written));
                    }
                    holders.insert(p.process_id());
                }
            }
        }
    }
    // A task only contributes its actual arguments to implicit sensitivity.
    // Timed latches must see transient input changes within one activation.
    let timed = |p: &sv::ir::CombProcess| {
        holders.contains(&p.process_id())
            || matches!(
                p.kind(),
                CombProcessKind::AlwaysLatch | CombProcessKind::AlwaysComb
            ) && (needs_combinational_host_request(module, p.body(), &mut HashSet::default())
                || p.body().iter().any(|s| {
                    let mut needs_wait = false;
                    // Run tasks (including report and immediate assertion actions)
                    // at activation, once per sensitivity event, even when a later
                    // write in the same slot restores the previous value.
                    s.walk(&mut |s| {
                        needs_wait |= match s {
                            // Deferred assertions wait for the slot to end. Keep
                            // their observers in the settle pass so an idle settle
                            // does not itself advance the simulation to Observed.
                            SourceStmt::SystemTask {
                                assertion: Some(a), ..
                            } if p.kind() == CombProcessKind::AlwaysComb
                                && a.deferral != celox_design::AssertionDeferral::None =>
                            {
                                false
                            }
                            // An explicit host settle must see termination before
                            // it returns, even with no timed process ready.
                            SourceStmt::SystemTask {
                                task: sv::ir::SystemTask::Finish | sv::ir::SystemTask::Fatal,
                                assertion: None,
                                ..
                            } => false,
                            SourceStmt::Call { name, args, .. } => {
                                p.kind() != CombProcessKind::AlwaysComb
                                    || !calls::combinational_call(
                                        module,
                                        name,
                                        args,
                                        matches!(p.body(), [SourceStmt::Call { .. }]),
                                    )
                            }
                            SourceStmt::SystemTask { .. } => true,
                            _ => false,
                        };
                    });
                    needs_wait
                }))
    };
    let triggered;
    let module = if !rtl && module.comb_processes().iter().any(timed) {
        triggered = module.clone().run_comb_and_latch_processes(timed);
        &triggered
    } else {
        module
    };
    // A publication must settle a forwarding driver before evaluating
    // its downstream samples. Leave other timed lists on ordinary waits.
    let armed = procedural::ModuleTables::shared_armed_inputs(module, shared);
    let forwards = |body: &[SourceStmt]| direct_process::forwards_armed_input(body, &armed);
    let select_list = |p: &sv::ir::InitialProcess| {
        p.level_sensitive()
            .is_some_and(|(_, body)| rtl || forwards(body))
    };
    let has_lists = module.initial_processes().iter().any(select_list);
    // A guarded wildcard may retain a value or share its destination
    // with an initial block. In timed mode it needs its own activation.
    // A simple two-state assignment without concurrent stimulus can
    // still use the settle pass.
    let timed_stimulus = !rtl
        && !four_state
        && module
            .initial_processes()
            .iter()
            .any(|p| !p.is_initializer());
    let shared_stars = if !rtl && !four_state && !timed_stimulus {
        always_star_processes_sharing_edge_variables(
            module,
            &constants,
            &parameters,
            foreign_writes,
        )
    } else {
        HashSet::default()
    };
    let star = |p: &sv::ir::CombProcess| {
        p.kind() == CombProcessKind::AlwaysStar
            && (needs_combinational_host_request(module, p.body(), &mut HashSet::default())
                || forwards(p.body())
                || four_state
                || rtl
                || timed_stimulus
                || shared_stars.contains(&p.process_id())
                || !matches!(
                    p.body(),
                    [SourceStmt::Assign {
                        nonblocking: false,
                        ..
                    }]
                ))
    };
    let settle_star = |p: &sv::ir::CombProcess| {
        (rtl || p.explicit_sensitivity().is_some() || forwards(p.body()))
            && !needs_combinational_host_request(module, p.body(), &mut HashSet::default())
    };
    let feedback = !rtl
        && module
            .initial_processes()
            .iter()
            .any(|p| !p.is_initializer());
    let has_star = module.comb_processes().iter().any(star);
    let inferred =
        |p: &sv::ir::CombProcess| allow_inferred_latches && p.kind() == CombProcessKind::AlwaysComb;
    let latch = |p: &sv::ir::CombProcess| p.kind() == CombProcessKind::AlwaysLatch;
    let has_stateful = module
        .comb_processes()
        .iter()
        .any(|p| latch(p) || inferred(p));
    let converted;
    let with_stars;
    let mut wildcard_waits = HashMap::default();
    let mut sensitivity = HashMap::<_, Vec<_>>::default();
    let module = if has_lists || has_star || has_stateful {
        let tables = procedural::ModuleTables::new(module, SharedAlways::default());
        let pm = procedural::ProcModule::new(
            module,
            &tables,
            &mut declarations.variables,
            &mut declarations.name_to_id,
            &constants,
            &parameters,
            four_state,
            &mut warnings,
        );
        let controls = if has_lists {
            let required = required_level_processes(
                module,
                &ModuleDrivers::new(module, &constants, &parameters),
            );
            let eligible = |p: &sv::ir::InitialProcess| {
                !required.contains(&p.creation_order())
                    && p.level_sensitive()
                        .is_some_and(|(items, body)| pm.can_lower_level_list(items, body))
            };
            if rtl
                && module
                    .initial_processes()
                    .iter()
                    .any(|p| select_list(p) && !eligible(p))
            {
                return None;
            }
            converted = module
                .clone()
                .lower_level_sensitive_processes(|p| select_list(p) && eligible(p));
            &converted
        } else {
            module
        };
        // Wildcard sensitivity covers entire identifiers, including reads
        // removed by constant folding. Explicit lists retain their slices.
        for p in controls.comb_processes().iter().filter(|p| {
            star(p)
                || p.explicit_sensitivity().is_some() && p.kind() == CombProcessKind::AlwaysStar
                || latch(p)
                || inferred(p)
        }) {
            let mut reads: Vec<_> = pm
                .comb_reads(p)
                .into_iter()
                .map(|a| {
                    (
                        a.id.0 as usize,
                        a.access.lsb,
                        a.access.msb - a.access.lsb + 1,
                    )
                })
                .collect();
            reads.sort_unstable();
            if p.kind() != CombProcessKind::AlwaysStar || settle_star(p) {
                // Generated charge-storage processes can share a source
                // order. Keep each process's sensitivity in encounter order.
                sensitivity
                    .entry(p.creation_order())
                    .or_default()
                    .push(reads);
            } else {
                let reads = reads.into_iter().map(|(i, _, _)| i).collect();
                if wildcard_waits.insert(p.creation_order(), reads).is_some() {
                    return None;
                }
            }
        }
        if !rtl && has_star {
            with_stars = controls
                .clone()
                .run_comb_processes_as_processes(!four_state, |_, p| star(p) && !settle_star(p));
            &with_stars
        } else {
            controls
        }
    } else {
        module
    };
    // A vector edge watches the least significant bit. An edge list
    // without a unique clock waits on each item independently. Neither
    // case describes a single clock domain with optional reset.
    // Ordinary event controls may share a target with another timed
    // procedure. Publish their NBAs in the same queue, including when
    // the other writer changes only a different slice of the value.
    let mut timed_targets = HashSet::default();
    if mode == Interpretation::Timed && !module.ff_processes().is_empty() {
        for p in module
            .initial_processes()
            .iter()
            .filter(|p| !p.is_initializer())
        {
            for stmt in p.body() {
                stmt.visit(
                    &mut |_| {},
                    &mut |lhs| {
                        timed_targets.insert(lhs.name());
                    },
                    &mut |_| {},
                );
            }
        }
    }
    let waits = if !rtl && !module.ff_processes().is_empty() {
        let tables = procedural::ModuleTables::new(module, shared);
        waiting_edges(
            module,
            &constants,
            &parameters,
            foreign_writes,
            &tables,
            EdgeStorage::Exclusive,
        )
    } else {
        HashSet::default()
    };
    let needs_wait = |p: &sv::ir::FfProcess| {
        waits.contains(&p.process_id()) || p.events().len() > 2
            || needs_host_request(module,p.body(),&mut HashSet::default())
            // A force or release can intervene after this edge. Stage the
            // unmodified RHS in the timed NBA queue, even for always_ff.
            || ((!forces.is_empty() || (!p.is_always_ff() && !timed_targets.is_empty())) && p.body().iter().any(|s| {
                let mut shared = false;
                s.visit(&mut |_| {}, &mut |lhs| {
                    shared |= !p.is_always_ff() && timed_targets.contains(lhs.name())
                        || !forces.is_empty() && declarations.name_to_id.get(lhs.name()).is_some_and(|id| forces.contains_key(&(id.0 as usize)));
                }, &mut |_| {});
                shared
            }))
            // Internally driven clocks may pulse within an activation.
            // For input clocks sample blocking writes in the domain, so
            // several host writes before a settle see the final level.
            // An edge sampler generated by the analyzer must run with the
            // other edge actions, before NBA publication. Its sampling call
            // is not a source process that needs to arm an explicit wait.
            || !p.is_synthetic() && p.body().iter().any(|s| {
                let external = |name: &str| declarations.name_to_id.get(name)
                    .and_then(|id| declarations.variables.get(id))
                    .is_some_and(|v| !v.hidden)
                    && !p.events().iter().all(|event| declarations.name_to_id.get(event.signal())
                        .and_then(|id| declarations.variables.get(id))
                        .is_some_and(|v| v.kind == VariableKind::Input));
                let mut wait = false;
                s.walk(&mut |stmt| wait |= match stmt {
                    SourceStmt::Assign { lhs, nonblocking: false, .. } => external(lhs.name()),
                    SourceStmt::AssignConcat { parts, nonblocking: false, .. } => parts.iter().any(|p| external(p.name())),
                    SourceStmt::DelayedNonblocking { .. } | SourceStmt::Eval(_) | SourceStmt::Call { .. }
                    | SourceStmt::SystemTask { .. } => true,
                    _ => false,
                });
                wait
            })
            || p.events().iter().any(|event| {
                declarations
                    .name_to_id
                    .get(event.signal())
                    .and_then(|id| declarations.variables.get(id))
                    .is_some_and(|v| v.width != 1)
            })
    };
    let ordered_samplers = if rtl {
        HashSet::default()
    } else {
        coverage::ordered_samplers(
            module,
            |name| declarations.name_to_id.get(name).copied(),
            needs_wait,
        )
    };
    let needs_wait =
        |p: &sv::ir::FfProcess| needs_wait(p) || ordered_samplers.contains(&p.process_id());
    let with_waits;
    let mut waiting_events = Vec::new();
    let module = if mode == Interpretation::Timed && module.ff_processes().iter().any(needs_wait) {
        with_waits = module.clone().run_edge_processes_as_processes(|process| {
            if !needs_wait(process) {
                return false;
            }
            if let Some(clock) = clock_event_from_ff_process(process) {
                let clock_id = declarations
                    .name_to_id
                    .get(clock.signal())
                    .map(|id| id.0 as usize);
                for event in process.events() {
                    if let Some(id) = declarations.name_to_id.get(event.signal()) {
                        let kind = match (event == clock, event.edge()) {
                            (true, _) => PortTypeKind::Clock,
                            (false, sv::ir::FfEdge::Pos) => PortTypeKind::ResetAsyncHigh,
                            (false, sv::ir::FfEdge::Neg) => PortTypeKind::ResetAsyncLow,
                        };
                        waiting_events.push((id.0 as usize, kind, clock_id));
                    }
                }
            }
            true
        });
        &with_waits
    } else {
        module
    };
    // Concurrent monitors evaluate their operands in Observed, but read
    // the static variables captured at the beginning of the time slot.
    let mut sampled = HashMap::default();
    let mut sampling = history::Sampling::default();
    if history::required(module) {
        let tables = procedural::ModuleTables::new(module, SharedAlways::default());
        let mut pm = procedural::ProcModule::new(
            module,
            &tables,
            &mut declarations.variables,
            &mut declarations.name_to_id,
            &constants,
            &parameters,
            four_state,
            &mut warnings,
        );
        let mut names = HashSet::default();
        sampling = history::Sampling::declare(module, &mut pm, &mut names)?;
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_unstable();
        for name in names {
            let Some(id) = pm.id(&name) else { continue };
            if pm.clocking_sample(id).ok()? {
                sampled.insert(name.clone(), name);
                continue;
            }
            if pm.is_hidden(id) {
                continue;
            }
            let copy = pm.sampled_copy(id)?;
            sampled.insert(name, copy);
        }
        declarations.next_id = pm.next_id;
    }
    // Bind explicitly clocked continuous-assignment histories before
    // collecting startup copies and slot-boundary shadows.
    for binding in clocked {
        binding
            .bind(&mut declarations.variables, &declarations.name_to_id)
            .ok()?;
    }
    let (sample_shadows, initial_copies) =
        procedural::sampled_and_initial_copies(module, &declarations.variables);
    let sample_shadows = sample_shadows
        .into_iter()
        .map(|(src, copy)| (src.0 as usize, copy.0 as usize))
        .collect();
    let initial_copies = initial_copies
        .into_iter()
        .map(|(src, copy)| (src.0 as usize, copy.0 as usize))
        .collect();
    // Keep strength samples in the same image as logic signals so a
    // monitor sees changes of strength even if the logic value stays X.
    let mut ranges = Vec::new();
    let mut resolved_drives = None;
    if module.comb_processes().iter().any(|p| {
        p.is_three_state_gate()
            || p.has_drive_strength()
            || !four_state
                && p.body().iter().any(|s| {
                    matches!(s,
            SourceStmt::Assign {rhs, ..} if needs_state_mode_rewrite(rhs, false))
                })
    }) {
        let drivers = ModuleDrivers::new(module, &constants, &parameters);
        let inouts = if four_state {
            HashSet::default()
        } else {
            inout_nets()?
        };
        let resolved = net_resolution::ResolvedNets::of(module, &drivers, four_state, |name| {
            inouts.contains(name)
        });
        let has_resolved_mos = module.comb_processes().iter().enumerate().any(|(i, p)| {
            resolved.zero_driver(i).is_some() && net_resolution::mos_inputs(p).next().is_some()
        });
        if !module.initial_processes().is_empty() || has_resolved_mos {
            let tables = procedural::ModuleTables::new(module, SharedAlways::default());
            let mut pm = procedural::ProcModule::new(
                module,
                &tables,
                &mut declarations.variables,
                &mut declarations.name_to_id,
                &constants,
                &parameters,
                four_state,
                &mut warnings,
            );
            strength_format::register(&mut pm, module, &drivers, &HashMap::default()).ok()?;
            declarations.next_id = pm.next_id;
            ranges = nets::observed_drives(&pm, module, &drivers)?;
            let prefix = strength_format::sample("");
            let driven: HashSet<usize> = ranges.iter().map(|(id, _)| *id).collect();
            let missing: Vec<_> = pm
                .name_to_id
                .iter()
                .filter_map(|(sample, &id)| {
                    let raw = sample.strip_prefix(&prefix)?;
                    let slot = id.0 as usize;
                    if driven.contains(&slot) {
                        return None;
                    }
                    let raw_id = pm.id(raw)?;
                    let right = match pm.var(raw_id).packed_ranges.as_slice() {
                        [(_, right)] => *right,
                        _ => 0,
                    };
                    let pass = format!("%pass_strength:{right}:{raw}");
                    let is_port = module.ports().iter().any(|port| port.name() == raw);
                    let expr = if pm.id(&pass).is_some() {
                        SourceExpr::Ident(pass)
                    } else if is_port || !drivers.local(raw).is_empty() {
                        sv::ast::driven_strength(
                            &SourceExpr::Ident(raw.to_owned()).into(),
                            sv::ir::DriveStrength::STRONG,
                        )
                        .into()
                    } else {
                        // Undriven local wire floats at HiZ0..HiZ1 (8'h87 = 135).
                        SourceExpr::Literal("8'd135".into())
                    };
                    Some((slot, vec![expr]))
                })
                .collect();
            ranges.extend(missing);
            ranges.sort_unstable_by_key(|(id, _)| *id);
        }
        resolved_drives = Some(resolved);
    }
    let mut plan = Plan {
        forces: forces.values().copied().collect(),
        name: module.name().to_owned(),
        allow_undriven_parts: true,
        evcd_ports: if dump_ports {
            vec![schedule::evcd_ports(
                module,
                &constants,
                &parameters,
                &declarations.variables,
                &declarations.port_order,
            )]
        } else {
            Vec::new()
        },
        sample_shadows,
        initial_copies,
        sensed_signals: Vec::new(),
        imports: declarations
            .package_variables
            .into_iter()
            .map(|(slot, package, name)| (slot.0 as usize, package, name))
            .collect(),
        embedded_strings: declarations
            .variables
            .iter()
            .filter_map(|(id, var)| Some((id.0 as usize, var.embedded_strings.as_ref()?.to_vec())))
            .collect(),
        variables: (0..declarations.next_id.0)
            .map(|index| {
                let id = SourceVarId(index);
                let var = declarations.variables.get(&id)?.to_symbolic_variable();
                Some(VariableInfo {
                    id,
                    path: var.path,
                    var_kind: var.kind,
                    signed: var.signed,
                    packed_ranges: var.packed_ranges,
                    packed_dims: var.packed_dims,
                    unpacked_ranges: var.unpacked_ranges,
                    metadata: var.metadata,
                })
            })
            .collect::<Option<_>>()?,
        initial: declarations
            .initial_memory_values
            .into_iter()
            .map(|initial| InitialStateValue {
                address: initial.address.0 as usize,
                data: initial.data,
            })
            .collect(),
        ..Plan::default()
    };
    let first_scratch = plan.variables.len();
    let assertion_control = plan
        .imports
        .iter()
        .find_map(|(slot, package, _)| (package == sv::ASSERTION_CONTROL_PACKAGE).then_some(*slot));
    let mut context = Context {
        assertion_control,
        locations: Default::default(),
        points: Default::default(),
        streams: Default::default(),
        forces,
        diagnostic,
        interconnects: nets.map(|m| &m.interconnect_names),
        sampled,
        sampling,
        armed,
        strings: declarations
            .variables
            .values()
            .any(|v| v.value_kind == celox_design::ValueKind::StrRef),
        unrolled: 0,
        named_blocks: Vec::new(),
        event_copies: Vec::new(),
        indices: Vec::new(),
        flush_site: None,
        property_changes: HashMap::default(),
        sites: Vec::new(),
        externs: Default::default(),
        report_homes: Vec::new(),
        clocked: false,
        comb_random: false,
        rtl_random: false,
        signed_random: false,
        process_random: None,
        calls: Default::default(),
        detached: HashMap::default(),
        pending_forks: 0,
        expanding: Vec::new(),
        fixed_row_indices: Default::default(),
        host_units: Default::default(),
        active_tasks: Vec::new(),
        in_postponed: false,
        declarations: {
            let mut index = HashMap::default();
            for (id, sub) in procedural::declarations(module) {
                index.entry(sub.name.as_str()).or_insert(id);
            }
            index
        },
        written_names: None,
        disable_epochs: HashMap::default(),
        host_functions: HashSet::default(),
        recursive_calls: HashSet::default(),
        shared_locals: HashSet::default(),
        timed_calls: HashSet::default(),
        framed_tasks: HashSet::default(),
        module,
        variables: &mut declarations.variables,
        names: &mut declarations.name_to_id,
        constants: &constants,
        parameters: &parameters,
        four_state,
    };
    // The first local, result or parameter normally gives the invocation
    // its instance-relative key. Void functions with no frame still need
    // a unique key when called from another subroutine.
    let mut has_static_result = false;
    for sub in module.subroutines() {
        has_static_result |= sub.return_var.is_some() && !sub.persistent_locals.is_empty();
        if !sub.is_task
            && sub.params.is_empty()
            && sub.return_var.is_none()
            && sub.automatic_locals.is_empty()
        {
            let (id, _) = super::direct_process::control::slot(
                &mut plan,
                &Expr {
                    width: 1,
                    signed: false,
                    op: Op::Const(0u8.into(), 0u8.into()),
                },
                "void",
            )?;
            context.calls.nullary.insert(sub.name.clone(), id);
        }
    }
    for group in sensitivity.values_mut() {
        group.reverse();
    }
    let mut seeds = None;
    // Only consult the full alias table on a repeated whole-wire driver.
    // Preserve the original process indices used by random streams.
    let mut seen = vec![false; plan.variables.len()];
    let mut redundant = None;
    for (id, operands) in ranges {
        if plan.variables[id].width != 8 {
            return None;
        }
        let mut parts = operands
            .into_iter()
            .map(|operand| context.operand(&operand))
            .collect::<Option<Vec<_>>>()?
            .into_iter();
        let mut range = parts.next()?;
        for value in parts {
            range = Expr {
                width: 8,
                signed: false,
                op: Op::Channel {
                    endpoints: vec![range, value],
                    resistive: false,
                },
            };
        }
        plan.comb.push(Stmt::Assign(id, range));
    }
    let mut strengths = HashMap::default();
    for (index, process) in module.comb_processes().iter().enumerate() {
        if process.kind() == CombProcessKind::ContinuousAssign
            && let [
                SourceStmt::Assign {
                    lhs: sv::ir::LValue::Ident(name),
                    ..
                },
            ] = process.body()
            && std::mem::replace(seen.get_mut(context.lookup(name)?)?, true)
            && redundant
                .get_or_insert_with(|| drivers::redundant_net_drivers(module))
                .contains(&index)
        {
            continue;
        }
        if let Some(condition) = process.condition()
            && context.constant(condition)? == 0
        {
            continue;
        }
        let driver = if process.kind() == CombProcessKind::ContinuousAssign {
            Driver::Continuous
        } else {
            Driver::Comb
        };
        if let Some(nets) = &resolved_drives
            && let Some(zero) = nets.zero_driver(index)
        {
            // Keep L/H distinct from X by resolving the two polarities
            // independently. This also retains released bits in two-state runs.
            let strength = process
                .drive_strength()
                .unwrap_or(sv::ir::DriveStrength::STRONG);
            if emit_mos_strength(
                &mut context,
                &mut plan,
                &mut strengths,
                process,
                driver,
                strength == sv::ir::DriveStrength::PULL,
            )? {
                continue;
            }
            let one = nets.one_driver(index).unwrap_or(process.body().first()?);
            for (stmt, zero, one) in [(zero, strength.zero, 0), (one, 0, strength.one)] {
                let value = context.statement(stmt, driver)?;
                strengths.insert(plan.comb.len(), sv::ir::DriveStrength { zero, one });
                plan.comb.push(value);
            }
            continue;
        }
        if process.is_three_state_gate() {
            // A single gate supplies its scheduled logic bit directly.
            // Overlaps must combine the scheduled strength bytes.
            if resolved_drives
                .as_ref()
                .is_some_and(|nets| nets.drives(index))
                && net_resolution::delayed_gate_range(process).is_some()
            {
                return None;
            }
            // The analyzer models each controlled gate with a mux per lane,
            // including a high-impedance drive strength. These values are
            // sufficient only for a single driver. Expose each terminal to
            // the scheduler so even overlaps within a concat are checked.
            let [statement] = process.body() else {
                return None;
            };
            match context.statement(statement, driver)? {
                Stmt::Parallel(parts) => plan.comb.extend(parts),
                stmt => plan.comb.push(stmt),
            }
            continue;
        }
        if process.has_drive_strength() {
            nets::check_strength(&mut context, process)?;
            strengths.insert(plan.comb.len(), process.drive_strength()?);
        }
        let seed = || seeds.get_or_insert_with(|| process_random_seeds(module))[&(2, index)];
        let after_initials = matches!(
            process.kind(),
            CombProcessKind::AlwaysComb | CombProcessKind::AlwaysLatch
        ) || (!four_state
            && process.kind() == CombProcessKind::AlwaysStar
            && process.explicit_sensitivity().is_none());
        let comb_start = plan.comb.len();
        let record_after_initials = |plan: &mut Plan, start: usize| {
            if !after_initials {
                return;
            }
            for stmt in &plan.comb[start..] {
                if let Stmt::OnChange(_, _, Some(base)) = stmt {
                    plan.after_initials.push(*base);
                }
                stmt.visit(&mut |_| {}, &mut |i| plan.after_initials.push(i));
            }
        };
        if latch(process)
            || process.kind() == CombProcessKind::AlwaysStar
                && (rtl
                    || process.explicit_sensitivity().is_some()
                    || direct_process::forwards_armed_input(process.body(), &context.armed))
        {
            let mut inputs = sensitivity.get_mut(&process.creation_order())?.pop()?;
            context.comb_random = true;
            let body = if latch(process) {
                context.ordered_body(process.body(), driver)?
            } else {
                context.body(process.body(), driver)?
            };
            context.comb_random = false;
            let body =
                stateful::streams(&mut context, &mut plan, process.process_id(), body, seed)?;
            let stmt = if latch(process) {
                // The implicit event expression excludes variables written
                // here. All stores share one activation, including per-bit
                // conditional stores in a charge-storage net.
                let mut self_read = false;
                for stmt in &body {
                    stmt.visit(&mut |_| {}, &mut |v| {
                        let before = inputs.len();
                        inputs.retain(|&(i, _, _)| i != v);
                        self_read |= before != inputs.len();
                    });
                }
                if self_read && !feedback {
                    return None;
                }
                stateful::observer(&mut plan, inputs, body)?
            } else {
                Stmt::OnChange(inputs, body, None)
            };
            plan.comb.push(stmt);
            record_after_initials(&mut plan, comb_start);
            continue;
        }
        if !rtl && process.explicit_sensitivity().is_some() {
            return None;
        }
        // Keep blocking assignments within a procedure in source order.
        // A single fixed part, like a whole variable, evaluates one
        // RHS. A reversed array slice or a concatenation can duplicate
        // it. Keep such stores out of the retained-result rule.
        context.calls.continuous = driver == Driver::Continuous
            && match process.body() {
                [
                    SourceStmt::Assign {
                        lhs: sv::ir::LValue::Ident(_),
                        ..
                    },
                ] => true,
                [
                    SourceStmt::Assign {
                        lhs:
                            lhs @ sv::ir::LValue::Select {
                                array_slice_reversed: false,
                                ..
                            },
                        ..
                    },
                ] if has_static_result => context.fixed_select_width(lhs).is_some(),
                _ => false,
            };
        context.calls.observable = false;
        context.comb_random = process.kind() == CombProcessKind::AlwaysComb;
        let mut stmt = match process.body() {
            [] => Stmt::Block(Vec::new()),
            [statement] => context.statement(statement, driver)?,
            body if driver == Driver::Comb => Stmt::Block(context.ordered_body(body, driver)?),
            body => Stmt::Block(context.body(body, driver)?),
        };
        // Starting the next activation flushes all the previous actions
        // of this process, including actions in arms no longer selected.
        if let Some(flush) = context.flush_site.take() {
            stmt = Stmt::Block(vec![Stmt::Emit(flush, Vec::new()), stmt]);
            context.calls.observable = true;
        }
        let observable =
            (context.comb_random || context.calls.continuous) && context.calls.observable;
        context.comb_random = false;
        context.calls.continuous = false;
        if driver == Driver::Comb {
            stateful::mark_locals(&mut stmt, context.variables);
            stmt.visit(&mut |_| {}, &mut |i| plan.procedural_outputs.push(i));
            // A procedure can drive both an array element and an unrelated
            // port. Expose independent writes to the normal checks for partial
            // drivers before inferring storage from a read of the same array.
            if !context.rtl_random
                && !context.signed_random
                && !observable
                && process.kind() == CombProcessKind::AlwaysComb
                && aliases.is_empty()
                && access::independent_procedure(&stmt)
            {
                match stmt {
                    Stmt::Block(parts) => plan.comb.extend(parts),
                    single => plan.comb.push(single),
                }
                record_after_initials(&mut plan, comb_start);
                continue;
            }
        }
        let draws = context.rtl_random || context.signed_random;
        // Check retention on the original body. The observer guarding a
        // stateful process deliberately keeps its outputs between activations.
        if draws || observable {
            // Run calls with externally visible effects once per activation.
            // A diagnostic site for a stalled loop has no such effect.
            if stmt.retains(&plan.variables) {
                return None;
            }
            let body = stateful::streams(
                &mut context,
                &mut plan,
                process.process_id(),
                vec![stmt],
                seed,
            )?;
            let observer = stateful::observed_comb(&mut context, &mut plan, process, body)?;
            plan.comb.push(observer);
            record_after_initials(&mut plan, comb_start);
            continue;
        }
        if inferred(process) && stateful::retains(&stmt, &plan.variables, &aliases) {
            warnings.push((
                crate::FrontendWarningKind::InferredLatch,
                process.site().cloned(),
            ));
            let mut inputs = sensitivity.get_mut(&process.creation_order())?.pop()?;
            stmt.visit(&mut |_| {}, &mut |v| inputs.retain(|&(i, _, _)| i != v));
            // A single process may assign several aliases. Preserve its
            // source order when another instance still needs a latch.
            if !stateful::writes_aliases(&stmt, &aliases)
                && let Some(parts) = stateful::partition(&stmt)
            {
                for part in parts {
                    let mut reads = HashSet::default();
                    part.visit(
                        &mut |v| {
                            reads.insert(v);
                        },
                        &mut |_| {},
                    );
                    let sensitivity = inputs
                        .iter()
                        .filter(|(i, _, _)| reads.contains(i))
                        .copied()
                        .collect();
                    let observer = stateful::observer(&mut plan, sensitivity, vec![part])?;
                    plan.comb.push(observer);
                }
                record_after_initials(&mut plan, comb_start);
                continue;
            }
            stmt = stateful::observer(&mut plan, inputs, vec![stmt])?;
        }
        if driver == Driver::Continuous
            && !process.has_drive_strength()
            && matches!(process.body(), [SourceStmt::AssignConcat { .. }])
        {
            push_continuous(&mut plan.comb, stmt);
        } else {
            plan.comb.push(stmt);
        }
        record_after_initials(&mut plan, comb_start);
    }
    nets::resolve(
        &mut context,
        &mut plan,
        &strengths,
        resolved_drives.as_ref(),
    )?;
    context.clocked = true;
    for (index, process) in module.ff_processes().iter().enumerate() {
        let clock = clock_event_from_ff_process(process)?;
        let clock_id = context.event(&mut plan, clock, false)?;
        context.sampling.select(true, index);
        let mut body = context.ordered_body(process.body(), Driver::Ff)?;
        // Every activation supersedes this procedure's pending deferred
        // actions, including a reset edge or an untaken assertion arm.
        if let Some(flush) = context.flush_site.take() {
            body.insert(0, Stmt::Emit(flush, Vec::new()));
        }
        let body = stateful::streams(&mut context, &mut plan, process.process_id(), body, || {
            seeds
                .get_or_insert_with(|| process_random_seeds(module))
                .get(&(0, index))
                .copied()
                .unwrap_or(UNSEEDED_PROCESS)
        })?;
        if process.events().len() > 1 {
            let [first, second] = process.events() else {
                return None;
            };
            let reset = if first == clock { second } else { first };
            let reset_id = context.event(&mut plan, reset, true)?;
            // Reflect the first associated clock. The reset still drives
            // every process that lists it, across all clock domains.
            plan.reset_clock_map.entry(reset_id).or_insert(clock_id);
            plan.ff.push((reset_id, body.clone()));
        }
        // An asynchronous reset executes the procedure, but only the
        // inferred clock advances the history (IEEE 1800-2023 16.9.3).
        let mut body = body;
        if context.sampling.has_history() {
            let gates = context.sampling.gates();
            if !gates.is_empty() {
                body.splice(0..0, context.body(&gates, Driver::Ff)?);
            }
            let updates = context.sampling.updates(&context.sampled)?;
            body.extend(context.body(&updates, Driver::Ff)?);
        }
        plan.ff.push((clock_id, body));
    }
    // Waits already observe these edges. Only reflect their port roles
    // on the public signals. A clock takes priority over an async reset.
    for &(id, kind, _) in &waiting_events {
        let meta = &mut plan.variables[id].metadata;
        if meta.width == 1 && meta.type_kind != PortTypeKind::Clock {
            meta.type_kind = kind;
        }
    }
    // Record the association after resolving roles. A signal can also
    // serve as a clock in a different procedure, or have a vector edge.
    for (id, kind, clock) in waiting_events {
        if kind != PortTypeKind::Clock
            && plan.variables[id].type_kind == kind
            && let Some(clock) = clock
            && plan.variables[clock].type_kind == PortTypeKind::Clock
        {
            plan.reset_clock_map.entry(id).or_insert(clock);
        }
    }
    context.clocked = false;
    for &key in shared_properties {
        let slot = context.lookup(&ff::property_changes(key))?;
        plan.call_writes.push(slot);
        context.property_changes.insert(
            key,
            Expr {
                width: ff::PROPERTY_CHANGES_WIDTH,
                signed: false,
                op: Op::Read(slot),
            },
        );
    }
    super::direct_process::lower(module, &mut plan, &mut context, wildcard_waits, rtl)?;
    // Moving an always_comb into the active queue must preserve its
    // diagnostics. Check the emitted body once per distinct port binding.
    if !activation_checks.is_empty() {
        for process in &plan.processes {
            let Some((site, mut targets)) = process.sv_index.and_then(|i| {
                activation_checks.remove(&module.initial_processes()[i].process_id())
            }) else {
                continue;
            };
            targets.retain(|&id| {
                context
                    .variables
                    .get(&SourceVarId(id as u32))
                    .is_some_and(|v| !v.hidden)
            });
            if aliases.iter().any(|groups| {
                let slots = stateful::bound_slots(plan.variables.len(), groups);
                process.activation_retains(&plan.variables, &slots, &targets)
            }) {
                if !allow_inferred_latches {
                    context.diagnostic.error = Some(sv::AnalyzerError::Unsupported(
                        "latch inference inside always_comb".into(),
                    ));
                    return None;
                }
                warnings.push((crate::FrontendWarningKind::InferredLatch, site));
            }
        }
    }
    plan.sites = std::mem::take(&mut context.sites);
    plan.report_homes.append(&mut context.report_homes);
    let first_connection = plan.comb.len();
    let identities = recording.map(|r| r.finish(&mut context, &plan));
    // Lowering slots have no source declarations. Their storage paths
    // still identify scheduler events and random streams in state files.
    // Mark this scope before appending the child declarations.
    for slot in &mut plan.variables[first_scratch..] {
        slot.hide_direct_path();
    }
    connections(&mut context, &mut plan, identities)?;
    plan.extern_functions.append(&mut context.externs.functions);
    if let Some(nets) = nets
        && !nets.interconnect_names.is_empty()
    {
        nets::join_ports(&mut plan, first_connection, nets, four_state)?;
    }
    // All detached calls must have been expanded into the invoking
    // process. They cannot execute synchronously inside an expression.
    if context.pending_forks != 0 {
        return None;
    }
    plan.functions.extend(context.calls.functions);
    plan.call_writes.extend(context.calls.writes);
    context.diagnostic.warnings.extend(warnings);
    Some(plan)
}

/// Propagate input net strengths and Table 28-8 attenuation through a
/// resolved MOS switch into polarity/strength drivers for `nets::resolve`.
/// Returns `Some(true)` if emitted, `Some(false)` if the switch has no
/// tracked input strength (ordinary strong inputs use the fixed-strength
/// split path), or `None` if direct lowering cannot represent the switch.
fn emit_mos_strength(
    context: &mut Context<'_>,
    plan: &mut Plan,
    strengths: &mut HashMap<usize, sv::ir::DriveStrength>,
    process: &sv::ir::CombProcess,
    driver: Driver,
    resistive: bool,
) -> Option<bool> {
    let lanes: Vec<_> = context.with_format_module(|pm| {
        net_resolution::mos_inputs(process)
            .map(|(enable, data)| (enable, data, strength_format::mos_range(pm, data)))
            .collect()
    });
    if lanes.is_empty() || lanes.iter().all(|(_, _, range)| range.is_none()) {
        return Some(false);
    }
    let [SourceStmt::Assign { lhs, .. }] = process.body() else {
        return None;
    };
    let width = context.target_width(lhs)?;
    if lanes.len() != width {
        return None;
    }
    // Evaluate each lane's passed 8-bit strength range once into a scratch slot.
    let mut range_slots = Vec::with_capacity(lanes.len());
    for (enable, data, range) in lanes {
        let input = range.map(Into::into).unwrap_or_else(|| {
            sv::ast::driven_strength(&data.clone().into(), sv::ir::DriveStrength::STRONG)
        });
        let passed: SourceExpr =
            sv::ast::mos_strength(enable.clone().into(), input, resistive).into();
        let value = context.operand(&passed)?;
        if value.width != 8 {
            return None;
        }
        let slot = stateful::slot(plan, "mos_strength", 8, false)?;
        plan.comb.push(Stmt::Assign(slot, value));
        range_slots.push(slot);
    }
    // Table 28-8 output strengths: non-resistive caps supply->strong (1..=6),
    // resistive maps {su,st}->pull (5), pu->weak (3), {la,we}->medium (2),
    // {me,sm}->small (1).
    let levels: &[u8] = if resistive {
        &[1, 2, 3, 5]
    } else {
        &[1, 2, 3, 4, 5, 6]
    };
    let nibble = |slot: usize, lsb: usize| Expr {
        width: 4,
        signed: false,
        op: Op::Select(
            Box::new(Expr {
                width: 8,
                signed: false,
                op: Op::Read(slot),
            }),
            lsb,
        ),
    };
    let level_eq = |field: Expr, level: u8| Expr {
        width: 1,
        signed: false,
        op: Op::Binary(
            BinaryOp::Eq,
            Box::new(field),
            Box::new(Expr {
                width: 4,
                signed: false,
                op: Op::Const(BigUint::from(level), BigUint::default()),
            }),
        ),
    };
    let bit = |value: u8, mask: u8| Expr {
        width: 1,
        signed: false,
        op: Op::Const(BigUint::from(value), BigUint::from(mask)),
    };
    let mux = |cond: Expr, then_expr: Expr, else_expr: Expr| Expr {
        width: 1,
        signed: false,
        op: Op::Mux(Box::new(cond), Box::new(then_expr), Box::new(else_expr)),
    };
    let pack = |mut bits: Vec<Expr>| -> Option<Expr> {
        if bits.len() == 1 {
            bits.pop()
        } else {
            Some(Expr {
                width: bits.len(),
                signed: false,
                op: Op::Concat(bits),
            })
        }
    };
    // Any 8-bit strength range (lo, hi) decomposes into at most two endpoint
    // drives: a definite drive at the weaker endpoint of a single-polarity
    // range and an ambiguous (L/H) drive at the stronger endpoint.
    for &s in levels {
        let p = 7 - s;
        let zero_bits: Vec<Expr> = range_slots
            .iter()
            .map(|&slot| {
                let lo = nibble(slot, 0);
                let hi = nibble(slot, 4);
                mux(
                    level_eq(hi, p),
                    bit(0, 0),
                    mux(level_eq(lo, p), bit(1, 1), bit(0, 1)),
                )
            })
            .collect();
        let stmt = context.write(lhs, pack(zero_bits)?, driver)?;
        strengths.insert(plan.comb.len(), sv::ir::DriveStrength { zero: s, one: 0 });
        plan.comb.push(stmt);

        let q = 8 + s;
        let one_bits: Vec<Expr> = range_slots
            .iter()
            .map(|&slot| {
                let lo = nibble(slot, 0);
                let hi = nibble(slot, 4);
                mux(
                    level_eq(lo, q),
                    bit(1, 0),
                    mux(level_eq(hi, q), bit(1, 1), bit(0, 1)),
                )
            })
            .collect();
        let stmt = context.write(lhs, pack(one_bits)?, driver)?;
        strengths.insert(plan.comb.len(), sv::ir::DriveStrength { zero: 0, one: s });
        plan.comb.push(stmt);
    }
    Some(true)
}

fn supported_type(ty: &sv::ir::Type) -> bool {
    // Arrays of unpacked structures have one flat allocation. Member
    // selects already include the analyzer's bounds checks. Unpacked
    // unions use the initial bit pattern of their first member.
    integral(ty)
        || ty.structure_identity().is_some()
        || ty.is_unpacked_union()
        || ty.is_chandle()
        || real::scalar(ty)
        || ty.kind() == sv::ir::TypeKind::String && ty.container().is_none()
        || matches!(
            ty.kind(),
            sv::ir::TypeKind::Object | sv::ir::TypeKind::Process
        )
}

fn integral(ty: &sv::ir::Type) -> bool {
    use sv::ir::TypeKind;
    matches!(
        ty.kind(),
        TypeKind::Bit | TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit | TypeKind::Event
    ) && ty.structure_identity().is_none()
        && !ty.is_unpacked_union()
        && !ty.is_chandle()
        && ty.container().is_none()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Driver {
    Continuous,
    Comb,
    Ff,
}

pub(super) struct Context<'a> {
    pub(super) assertion_control: Option<usize>,
    pub(super) locations: staging::Locations,
    pub(super) points: HashMap<usize, Vec<staging::Point>>,
    pub(super) streams: HashMap<(sv::ir::ProcessId, staging::StreamKind), SourceVarId>,
    forces: HashMap<usize, Force>,
    pub(super) diagnostic: &'a mut Diagnostics,
    pub(super) interconnects: Option<&'a HashSet<String>>,
    armed: HashSet<String>,
    pub(super) sampled: HashMap<String, String>,
    pub(super) sampling: history::Sampling,
    pub(super) strings: bool,
    pub(super) unrolled: usize,
    named_blocks: Vec<u64>,
    event_copies: Vec<(usize, DomainKind, usize)>,
    pub(super) indices: Vec<(String, sv::ir::ConstExpr)>,
    pub(super) flush_site: Option<usize>,
    // Calls can bind reports while a process is lowering an expression.
    // All code in the module shares this table until children are linked.
    pub(super) sites: Vec<RuntimeEventSite>,
    externs: procedural::Externs,
    pub(super) report_homes: Vec<(usize, celox_design::SiteHome)>,
    clocked: bool,
    comb_random: bool,
    rtl_random: bool,
    pub(super) signed_random: bool,
    pub(super) process_random: Option<bool>,
    calls: calls::Calls,
    pub(super) detached: HashMap<usize, procedural::SubroutineId>,
    pub(super) pending_forks: usize,
    pub(super) expanding: Vec<usize>,
    pub(super) fixed_row_indices: HashSet<usize>,
    pub(super) host_units: HashMap<super::direct_process::CallKey, super::direct_process::CallBody>,
    pub(super) active_tasks: Vec<procedural::SubroutineId>,
    pub(super) in_postponed: bool,
    pub(super) disable_epochs: HashMap<u64, usize>,
    pub(super) host_functions: HashSet<procedural::SubroutineId>,
    pub(super) recursive_calls: HashSet<procedural::SubroutineId>,
    pub(super) shared_locals: HashSet<procedural::SubroutineId>,
    pub(super) timed_calls: HashSet<procedural::SubroutineId>,
    pub(super) framed_tasks: HashSet<procedural::SubroutineId>,
    pub(super) property_changes: HashMap<u32, Expr>,
    pub(super) module: &'a sv::ir::Module,
    // Resolve a call to the same declaration index used by the staged
    // compiler. Preserve first-declaration lookup order.
    declarations: HashMap<&'a str, procedural::SubroutineId>,
    written_names: Option<WrittenNames>,
    pub(super) variables: &'a mut HashMap<SourceVarId, SvVariable>,
    names: &'a mut VariableNames,
    pub(super) constants: &'a HashMap<String, i128>,
    pub(super) parameters: &'a HashMap<String, (usize, bool)>,
    pub(super) four_state: bool,
}

impl CallDefinitions for Context<'_> {
    fn subroutine(&self, name: &str) -> Option<&sv::ir::Subroutine> {
        self.declaration(name).map(|(_, sub)| sub)
    }

    fn dpi_import(&self, name: &str) -> Option<&sv::ir::DpiImport> {
        self.module.dpi_imports().iter().find(|i| i.name() == name)
    }

    fn subroutine_writes(&self, subroutine: &str, name: &str) -> Option<bool> {
        self.written_names.as_ref()?.writes(subroutine, name)
    }
}

impl<'module> Context<'module> {
    // Only a loop scan needs transitive writes. Share the same call graph
    // representation as procedural lowering across all loops of this module.
    fn prepare_loop_writes(&mut self) {
        if !self.declarations.is_empty() && self.written_names.is_none() {
            self.written_names = Some(WrittenNames::of(
                self,
                self.module.subroutines().iter().map(AsRef::as_ref),
            ));
        }
    }

    /// A real step may round back to the previous bit pattern. Only
    /// diagnose a stall if the body cannot end the loop independently.
    fn loop_progress(
        &mut self,
        init: &[SourceStmt],
        condition: Option<&SourceExpr>,
        step: &[SourceStmt],
        body: &[SourceStmt],
    ) -> Option<(usize, usize)> {
        let shape = procedural::counted_for_loop(init, condition, step)?;
        self.prepare_loop_writes();
        let id = self.names.get(shape.var)?;
        let var = self.variables.get(id)?;
        if var.float.is_some() {
            let test = condition?;
            if (!shape.has_real_step() && shape.integral_step().is_none())
                || procedural::expr_calls(test, &mut |_| true)
                || procedural::stmts_may_jump(body, false)
            {
                return None;
            }
            let mut reads = HashSet::default();
            procedural::expr_idents(test, &mut reads);
            if reads
                .iter()
                .any(|name| procedural::body_writes(self, body, name))
            {
                return None;
            }
        } else {
            shape.integral_step()?;
        }
        let process = if self.clocked {
            "always_ff"
        } else {
            "combinational process"
        };
        let message = format!(
            "Non-progressing for loop in {process} (loop variable `{}`)",
            var.path.first()?
        );
        Some((
            id.0 as usize,
            super::direct_process::fatal_site(self, message),
        ))
    }

    pub(super) fn loop_values(
        &mut self,
        init: &[SourceStmt],
        condition: Option<&SourceExpr>,
        step: &[SourceStmt],
        body: &[SourceStmt],
    ) -> Option<procedural::LoopVariable> {
        self.prepare_loop_writes();
        let bounds = procedural::LoopBounds {
            constants: self.constants,
            parameter_types: self.parameters,
            variable_type: &|name| {
                let var = self.variables.get(self.names.get(name)?)?;
                (var.hidden && !self.armed.contains(name)).then_some((var.width, var.signed))
            },
            calls: self,
        };
        let variable = bounds.values(init, condition, step, body)?;
        let total = self.unrolled + variable.values.len();
        if total > procedural::MAX_UNROLLED_ITERATIONS {
            return None;
        }
        self.unrolled = total;
        Some(variable)
    }

    pub(super) fn clocked_loop_values(
        &mut self,
        init: &[SourceStmt],
        condition: Option<&SourceExpr>,
        step: &[SourceStmt],
        body: &[SourceStmt],
        limit: usize,
    ) -> Option<procedural::LoopVariable> {
        // Preserve compact nested array loops with private iterators.
        // This specialization targets clocked loops with a visible counter.
        if !matches!(init, [SourceStmt::Assign { .. }]) {
            return None;
        }
        self.prepare_loop_writes();
        let bounds = procedural::LoopBounds {
            constants: self.constants,
            parameter_types: self.parameters,
            variable_type: &|name| {
                let id = self.names.get(name)?;
                let var = self.variables.get(id)?;
                (var.float.is_none()
                    && !self.forces.contains_key(&(id.0 as usize))
                    && !self.armed.contains(name))
                .then_some((var.width, var.signed))
            },
            calls: self,
        };
        let remaining = procedural::MAX_UNROLLED_ITERATIONS.checked_sub(self.unrolled)?;
        bounds.counted_values(init, condition, step, body, remaining.min(limit))
    }

    fn event(&mut self, plan: &mut Plan, event: &sv::ir::FfEvent, reset: bool) -> Option<usize> {
        use sv::ir::FfEdge;
        let id = self.names.get(event.signal())?.0 as usize;
        let kind = match (reset, event.edge()) {
            (false, FfEdge::Pos) => DomainKind::ClockPosedge,
            (false, FfEdge::Neg) => DomainKind::ClockNegedge,
            (true, FfEdge::Pos) => DomainKind::ResetAsyncHigh,
            (true, FfEdge::Neg) => DomainKind::ResetAsyncLow,
        };
        let variable = plan.variables.get(id)?;
        if variable.width != 1 {
            return None;
        }
        // The event table associates one polarity and role with each
        // address. Additional edges sense the same signal directly via
        // `EventTopology::sensed_signals`, sharing physical storage without
        // a combinational copy assignment.
        let id = if variable.kind != DomainKind::Other && variable.kind != kind {
            if let Some((_, _, copy)) = self
                .event_copies
                .iter()
                .find(|(src, k, _)| *src == id && *k == kind)
            {
                return Some(*copy);
            }
            let four_state = variable.is_4state;
            let suffix = match kind {
                DomainKind::ClockPosedge => "posedge",
                DomainKind::ClockNegedge => "negedge",
                DomainKind::ResetAsyncHigh => "reset_high",
                DomainKind::ResetAsyncLow => "reset_low",
                DomainKind::Other => "event",
            };
            let mut path = variable.path.clone();
            if let Some(last) = path.last_mut() {
                last.push('@');
                last.push_str(suffix);
            }
            let copy = stateful::slot(plan, "event", 1, four_state)?;
            plan.variables[copy].path = path;
            plan.sensed_signals.push((copy, id));
            self.event_copies.push((id, kind, copy));
            copy
        } else {
            id
        };
        let variable = plan.variables.get_mut(id)?;
        variable.metadata.kind = kind;
        variable.metadata.type_kind = match kind {
            DomainKind::ResetAsyncHigh => PortTypeKind::ResetAsyncHigh,
            DomainKind::ResetAsyncLow => PortTypeKind::ResetAsyncLow,
            _ => PortTypeKind::Clock,
        };
        Some(id)
    }

    fn body(&mut self, statements: &[SourceStmt], driver: Driver) -> Option<Vec<Stmt>> {
        let mut body = Vec::with_capacity(statements.len());
        for source in statements {
            let stmt = self.statement_after(source, driver, body.last())?;
            self.append_branch(&mut body, stmt, driver);
        }
        Some(body)
    }

    pub(super) fn declaration(
        &self,
        name: &str,
    ) -> Option<(procedural::SubroutineId, &'module sv::ir::Subroutine)> {
        let id = *self.declarations.get(name)?;
        Some((id, id.resolve(self.module)))
    }

    pub(super) fn host_function(&self, name: &str) -> bool {
        self.declarations
            .get(name)
            .is_some_and(|id| self.host_functions.contains(id))
    }

    pub(super) fn task(&self, name: &str) -> Option<&'module sv::ir::Subroutine> {
        self.declaration(name)
            .map(|(_, sub)| sub)
            .filter(|sub| sub.is_task)
    }

    pub(super) fn observes_write(&self, stmt: &SourceStmt) -> bool {
        if self.armed.is_empty() {
            return false;
        }
        let mut armed = false;
        stmt.visit(
            &mut |_| {},
            &mut |lhs| armed |= self.armed.contains(lhs.name()),
            &mut |_| {},
        );
        armed
    }

    /// Give a captured host result its own source type while binding the
    /// rest of the expression. The frame already owns the slot.
    pub(super) fn temporary(
        &mut self,
        plan: &Plan,
        value: Expr,
        precision: Option<celox_design::FloatPrecision>,
    ) -> Option<SourceExpr> {
        let Op::Read(slot) = value.op else {
            return None;
        };
        let info = plan.variables.get(slot)?;
        let name = info.path.first()?.clone();
        let mut var = SvVariable::temporary(name.clone(), info.width, info.signed, info.is_4state);
        var.activation_scratch = true;
        var.float = precision;
        var.value_kind = info.value_kind;
        self.strings |= info.value_kind == celox_design::ValueKind::StrRef;
        self.variables.insert(info.id, var);
        self.names.insert(name.clone(), info.id);
        Some(SourceExpr::Ident(name))
    }

    pub(super) fn hidden(&self, name: &str) -> bool {
        self.names
            .get(name)
            .and_then(|id| self.variables.get(id))
            .is_some_and(|v| v.hidden)
    }

    pub(super) fn is_static_task_formal(&self, name: &str) -> bool {
        self.active_tasks
            .iter()
            .map(|id| id.resolve(self.module))
            .filter(|task| task.is_task)
            .any(|task| {
                task.params.iter().any(|p| {
                    p.name == name
                        && !task.automatic_locals.contains(&p.name)
                        && self.hidden(&p.name)
                })
            })
    }

    // Another activation may overwrite a static task argument during
    // suspension. Hidden formals do not publish those changes to waiters.
    fn check_wait_inputs(&mut self, expr: &SourceExpr, kind: &str) -> Option<()> {
        if self.active_tasks.is_empty() {
            return Some(());
        }
        let mut names = HashSet::default();
        ff::collect_level_reads(expr, &mut names, |name| self.subroutine(name));
        if self
            .active_tasks
            .iter()
            .map(|id| id.resolve(self.module))
            .filter(|task| task.is_task)
            .any(|task| {
                task.params.iter().any(|p| {
                    !task.automatic_locals.contains(&p.name)
                        && names.contains(&p.name)
                        && self.hidden(&p.name)
                })
            })
        {
            self.diagnostic.error.get_or_insert_with(|| {
                procedural::unsupported(format!("{kind} reading a static task argument"))
            });
            return None;
        }
        Some(())
    }

    pub(super) fn check_event(
        &mut self,
        item: &sv::ir::EventItem,
        process: &celox_frontend_core::direct::Process,
    ) -> Option<()> {
        // Signal waits read the expression and its iff gate from live
        // storage. Named events also capture handles, so keep their
        // existing check for gates that another activation can change.
        if ff::events::named_item(&item.expr).is_some()
            && let Some(gate) = &item.iff
        {
            self.check_wait_inputs(gate, "event expression")?;
        }
        if matches!(item.expr, SourceExpr::Ident(_)) || ff::events::named_item(&item.expr).is_some()
        {
            return Some(());
        }
        let property = !ff::heap_reads(|name| self.subroutine(name), &item.expr).is_empty();
        if ff::events::impure_call_reading(
            self,
            &item.expr,
            |name| self.hidden(name),
            |op| property && ff::property_read(op),
        )
        .is_some()
        {
            return None;
        }
        // A property event captures its gate on entry. It cannot depend
        // on a value another activation may change during the wait.
        if property && let Some(iff) = &item.iff {
            let mut calls = Vec::new();
            procedural::collect_calls(iff, &mut calls);
            let mut names = HashSet::default();
            procedural::expr_idents(iff, &mut names);
            if !calls.is_empty()
                || !names.iter().all(|name| {
                    self.constants.contains_key(name)
                        || self.lookup(name).is_some_and(|id| {
                            process.frame.as_ref().is_some_and(|frame| {
                                // Both private scratch and captured cells
                                // belong to this waiting activation.
                                frame.private.contains(&id)
                                    || frame.locals.iter().any(|(slot, _)| *slot == id)
                            })
                        })
                })
            {
                return None;
            }
        }
        Some(())
    }

    pub(super) fn wait_dependencies(&mut self, condition: &SourceExpr) -> Option<Vec<usize>> {
        self.check_wait_inputs(condition, "wait condition")?;
        let mut names = HashSet::default();
        ff::collect_level_reads(condition, &mut names, |name| self.subroutine(name));
        let mut inputs = BTreeSet::new();
        for name in names {
            if !self.hidden(&name)
                && let Some(slot) = self.lookup(&name)
            {
                inputs.insert(slot);
            }
        }
        for change in ff::property_wait_terms(
            self,
            condition,
            |name| self.hidden(name),
            |field| match field.key {
                sv::ir::ChangeKey::Property(key) => self.property_changes.get(&key),
                _ => None,
            },
        )
        .ok()?
        {
            change.reads(&mut |i| {
                inputs.insert(i);
            });
        }
        Some(inputs.into_iter().collect())
    }

    pub(super) fn wait_condition(&mut self, condition: &SourceExpr) -> Option<Expr> {
        self.check_wait_inputs(condition, "wait condition")?;
        // Object loads already carry the counter as an input. Check the
        // same restrictions as compiled waits before binding the predicate.
        ff::property_wait_terms(
            self,
            condition,
            |name| self.hidden(name),
            |field| match field.key {
                sv::ir::ChangeKey::Property(key) => self.property_changes.get(&key),
                _ => None,
            },
        )
        .ok()?;
        self.condition(condition)
    }

    pub(super) fn lookup(&self, name: &str) -> Option<usize> {
        Some(self.names.get(name)?.0 as usize)
    }

    /// A procedural @* watches identifiers even in folded branches. A
    /// dynamic position on a write is a read, the destination itself isn't.
    pub(super) fn implicit_sensitivity(
        &mut self,
        body: &[SourceStmt],
        always_comb: bool,
    ) -> Option<ff::events::ImplicitSensitivity> {
        let tables = procedural::ModuleTables::new(self.module, SharedAlways::default());
        let mut warnings = Vec::new();
        let pm = procedural::ProcModule::new(
            self.module,
            &tables,
            self.variables,
            self.names,
            self.constants,
            self.parameters,
            self.four_state,
            &mut warnings,
        );
        pm.implicit_sensitivity(body, always_comb).ok()
    }

    fn load_reports(&mut self, site: Option<&sv::ir::SourceSpan>) -> [usize; 2] {
        celox_frontend_core::direct::memory_reports(
            &mut self.sites,
            self.module.name(),
            procedural::report_location(site),
        )
    }

    // A dynamic filename is an ordinary string operand, so it participates in
    // instance relocation and is evaluated when the process reaches the task.
    fn memory_filename(&mut self, first: &sv::ir::SystemTaskArg<SourceExpr>) -> Option<Expr> {
        match first {
            sv::ir::SystemTaskArg::Expr(e) => self.string_value(e),
            sv::ir::SystemTaskArg::Str(_) => Some(Expr {
                width: 32,
                signed: false,
                op: Op::String(Vec::new()),
            }),
            _ => None,
        }
    }

    pub(super) fn memory_load(
        &mut self,
        format: sv::ir::MemoryFormat,
        inline: bool,
        args: &[sv::ir::SystemTaskArg<SourceExpr>],
        site: Option<&sv::ir::SourceSpan>,
    ) -> Option<Stmt> {
        let source = if inline {
            Some(
                procedural::StringMemoryLoad::from_args(sv::ir::SystemTask::Sreadmem(format), args)
                    .ok()?,
            )
        } else {
            None
        };
        let args = source.as_ref().map_or(args, |s| s.args.as_slice());
        let tables = procedural::ModuleTables::new(self.module, SharedAlways::default());
        let mut warnings = Vec::new();
        let mut pm = procedural::ProcModule::new(
            self.module,
            &tables,
            self.variables,
            self.names,
            self.constants,
            self.parameters,
            self.four_state,
            &mut warnings,
        );
        if let Some(target) = procedural::container_load(args) {
            use celox_frontend_core::direct::SequenceLoad;
            let load = pm
                .readmem_container_load(format, args, &target, site)
                .ok()?;
            // The reader returns zero-based positions for sequences and
            // the actual index bit patterns for integral associative keys.
            if load.element_width > 64 {
                return None;
            }
            let mut values = vec![self.expr(target.value, None)?];
            if !inline && load.file.is_empty() {
                values.push(self.memory_filename(args.first()?)?);
            }
            for i in 2..4 {
                let value = match args.get(i) {
                    Some(sv::ir::SystemTaskArg::Expr(expr)) => self.expr(expr, None)?,
                    None | Some(sv::ir::SystemTaskArg::Empty) => Expr {
                        width: 64,
                        signed: true,
                        op: Op::Const(0u8.into(), 0u8.into()),
                    },
                    _ => return None,
                };
                values.push(value);
            }
            let reports = self.load_reports(site);
            let sequence = SequenceLoad {
                descriptor: celox_frontend_core::memory_file::encode_descriptor(&load),
                source: source.as_ref().map_or(load.file, |s| s.text.clone()),
                inline,
                layout: ff::containers::parameter(&target.layout, self.four_state),
                four_state: self.four_state && !target.layout.two_state,
                reports,
            };
            // Keep signal writes explicit for dependency tracking. A property
            // receiver can change as the file and bounds are evaluated, so
            // the reader captures it and stores through that same reference.
            let slot = match &values.first()?.op {
                Op::Read(slot) => Some(*slot),
                Op::Object(method, _)
                    if matches!(**method, celox_frontend_core::direct::ObjectMethod::Load(_)) =>
                {
                    None
                }
                _ => return None,
            };
            let value = Expr {
                width: 32,
                signed: false,
                op: Op::ReadSequence(Box::new(sequence), values),
            };
            return Some(match slot {
                Some(slot) => Stmt::Assign(slot, value),
                None => Stmt::Eval(value),
            });
        }
        let (id, load) = pm.readmem_load(format, args, None, None, site).ok()?;
        use celox_design::MemoryFileAddressing::{EnumRange, Range};
        let (Range { start, finish, .. } | EnumRange { start, finish, .. }) = load.addressing
        else {
            return None;
        };
        let dest = id.0 as usize;
        let width = self.variables.get(&id)?.width;
        let mut values = vec![Expr {
            width,
            signed: false,
            op: Op::Read(dest),
        }];
        if !inline && load.file.is_empty() {
            values.push(self.memory_filename(args.first()?)?);
        }
        for (arg, default) in args[2..].iter().zip([start, finish]) {
            values.push(match arg {
                sv::ir::SystemTaskArg::Expr(e) => self.expr(e, None)?,
                sv::ir::SystemTaskArg::Str(text) => {
                    let bytes = procedural::unescape(text).ok()?;
                    Expr {
                        width: (bytes.len() * 8).max(8),
                        signed: false,
                        op: Op::Const(BigUint::from_bytes_be(&bytes), 0u8.into()),
                    }
                }
                sv::ir::SystemTaskArg::Empty => Expr {
                    width: 128,
                    signed: true,
                    op: Op::Const(parameter_value_bits(default, 128), 0u8.into()),
                },
            });
        }
        let value = Expr {
            width,
            signed: false,
            op: Op::ReadMemory(
                Box::new(celox_frontend_core::direct::FixedLoad {
                    descriptor: load,
                    text: source.map(|s| s.text),
                    reports: self.load_reports(site),
                }),
                values,
            ),
        };
        Some(Stmt::Assign(dest, value))
    }

    pub(super) fn file_shape(&mut self, name: &str) -> Option<(bool, i128, i128, usize)> {
        let id = *self.names.get(name)?;
        let var = self.variables.get(&id)?;
        let memory = !var.array_dims.is_empty();
        let (left, right, bits) = if memory {
            if var.array_dims.len() != 1 {
                return None;
            }
            let tables = procedural::ModuleTables::new(self.module, SharedAlways::default());
            let mut warnings = Vec::new();
            let pm = procedural::ProcModule::new(
                self.module,
                &tables,
                self.variables,
                self.names,
                self.constants,
                self.parameters,
                self.four_state,
                &mut warnings,
            );
            pm.file_memory_shape(id).ok()?
        } else {
            (0, 0, var.width)
        };
        Some((memory, left, right, bits))
    }
    pub(super) fn time_format(
        &mut self,
        args: &[sv::ir::SystemTaskArg<SourceExpr>],
    ) -> Option<(usize, Expr)> {
        use sv::ir::SystemTaskArg::{Empty, Expr as Value, Str};
        let [
            Value(units),
            Value(precision),
            suffix,
            Value(width),
            Value(tick),
        ] = args
        else {
            return None;
        };
        let id = self.lookup(ff::TIME_FORMAT)?;
        let number = |ctx: &mut Self, value| ctx.sized(value, 32, true);
        let mut values = vec![number(self, units)?, number(self, precision)?];
        let (string, suffix) = match suffix {
            Value(e) if self.is_string(e) => (true, self.string_value(e)?),
            Value(e) => (false, self.expr(e, None)?),
            Str(_) | Empty => {
                let bytes = if let Str(text) = suffix {
                    procedural::unescape(text).ok()?
                } else {
                    Vec::new()
                };
                (
                    true,
                    Expr {
                        width: celox_design::HANDLE_WIDTH,
                        signed: false,
                        op: Op::String(bytes),
                    },
                )
            }
        };
        values.extend([suffix, number(self, width)?, number(self, tick)?]);
        Some((
            id,
            Expr {
                width: celox_design::time_format::WIDTH,
                signed: false,
                op: Op::TimeFormat(string, values),
            },
        ))
    }

    pub(super) fn default_format(&self, arg: &SourceExpr) -> Option<&'static str> {
        if self.precision(arg).is_some() {
            Some("#g")
        } else {
            self.is_string(arg).then_some("s")
        }
    }

    pub(super) fn target(&self, name: &str, driver: Driver) -> Option<(usize, usize)> {
        let index = self.lookup(name)?;
        let variable = self.variables.get(&SourceVarId(index as u32))?;
        // A structure parent has no storage. Its leaves do, so declaration
        // ordinals can diverge from storage indices after the first parent.
        let net = if variable.hidden {
            false
        } else if let Some(port) = self.module.ports().get(index).filter(|p| p.name() == name) {
            port.is_net()
        } else if let Some(signal) = index
            .checked_sub(self.module.ports().len())
            .and_then(|i| self.module.signals().get(i))
            .filter(|s| s.name() == name)
        {
            signal.is_net()
        } else if variable.kind.is_port() {
            self.module
                .ports()
                .iter()
                .find(|p| p.name() == name)?
                .is_net()
        } else {
            self.module
                .signals()
                .iter()
                .find(|s| s.name() == name)?
                .is_net()
        };
        if variable.kind == VariableKind::Input || net && driver != Driver::Continuous {
            return None;
        }
        Some((index, variable.width))
    }

    pub(super) fn assignment(
        &mut self,
        name: &str,
        rhs: &SourceExpr,
        driver: Driver,
    ) -> Option<(usize, Expr)> {
        let (index, width) = self.target(name, driver)?;
        let variable = self.variables.get(&SourceVarId(index as u32))?;
        let expr = if let Some(precision) = variable.float {
            let scalar = variable.array_dims.is_empty();
            let rhs = self.prepare(rhs, self.four_state)?;
            if scalar {
                self.real_operand(&rhs, precision)?
            } else {
                // Whole arrays, including rows used as input arguments,
                // already contain one IEEE payload per element (7.6).
                self.sized(&rhs, width, false)?
            }
        } else if variable.value_kind == celox_design::ValueKind::StrRef
            && variable.array_dims.is_empty()
        {
            self.string_value(rhs)?
        } else {
            self.expr(rhs, Some(width))?
        };
        let expr = match self.force_mask(index, driver) {
            Some(force) => forces::select(force, expr, None, self.four_state),
            None => expr,
        };
        Some((index, expr))
    }

    pub(super) fn statement(&mut self, statement: &SourceStmt, driver: Driver) -> Option<Stmt> {
        self.statement_after(statement, driver, None)
    }

    fn statement_after(
        &mut self,
        statement: &SourceStmt,
        driver: Driver,
        previous: Option<&Stmt>,
    ) -> Option<Stmt> {
        if driver == Driver::Ff {
            let local = |name: &str| {
                self.names
                    .get(name)
                    .and_then(|id| self.variables.get(id))
                    .is_some_and(|v| v.hidden)
            };
            // Local and visible blocking stores both execute while sampling.
            // Only visible stores need the scheduler's active commit phase.
            let blocking = match statement {
                SourceStmt::Local { name, .. } => local(name),
                SourceStmt::Assign {
                    lhs,
                    nonblocking: false,
                    ..
                } => local(lhs.name()),
                SourceStmt::AssignConcat {
                    parts,
                    nonblocking: false,
                    ..
                } => parts.iter().all(|p| local(p.name())),
                _ => false,
            };
            if blocking {
                return Some(Stmt::Blocking(Box::new(
                    self.statement(statement, Driver::Comb)?,
                )));
            }
            if matches!(
                statement,
                SourceStmt::Assign {
                    nonblocking: false,
                    ..
                } | SourceStmt::AssignConcat {
                    nonblocking: false,
                    ..
                }
            ) {
                return Some(Stmt::Active(Box::new(
                    self.statement(statement, Driver::Comb)?,
                )));
            }
        }
        match statement {
            SourceStmt::Call {
                name,
                args,
                arg_order,
            } if driver != Driver::Continuous => self.call_statement(name, args, arg_order, driver),
            SourceStmt::SystemTask {
                task: sv::ir::SystemTask::Timeformat,
                args,
                ..
            } => {
                let (id, value) = self.time_format(args)?;
                let store = Stmt::Assign(id, value);
                Some(if driver == Driver::Ff {
                    Stmt::Active(Box::new(store))
                } else {
                    store
                })
            }
            // Clocked system tasks see the values before NBA publication.
            // Elaboration folds scope and parameter queries to literals.
            SourceStmt::Eval(SourceExpr::Literal(_)) => Some(Stmt::Block(Vec::new())),
            SourceStmt::Eval(expr)
                if driver == Driver::Comb && !self.clocked
                    && let Some((row, source)) = record_row_assignment(self.module, expr, self.constants, self.parameters) =>
            {
                let value = self.expr(source, Some(celox_design::HANDLE_WIDTH))?;
                self.drive_record_row(row, value, driver)
            }
            SourceStmt::Eval(expr)
                // Inlined calls lower their blocking body with Driver::Comb
                // but still execute exactly once on the enclosing edge.
                if driver == Driver::Ff
                    || self.clocked
                    || self.comb_random
                    || !procedural::tagged_actual_guards(expr).is_empty() =>
            {
                Some(Stmt::Eval(self.expr(expr, None)?))
            }
            SourceStmt::SystemTask {
                task,
                args,
                site,
                home,
                assertion: Some(assertion),
            } if (self.comb_random || driver == Driver::Ff)
                && assertion.deferral != celox_design::AssertionDeferral::None =>
            {
                let queue = *self.flush_site.get_or_insert_with(|| {
                    let index = self.sites.len();
                    self.sites.push(procedural::deferred_flush_point());
                    index
                });
                let celox_frontend_core::direct::Action::Emit(index, operands) =
                    super::direct_process::event(self, *task, args, site.as_ref(), home.as_ref())?
                else {
                    return None;
                };
                self.sites[index].assertion = Some(assertion.clone());
                self.sites[index].deferred = Some(celox_design::DeferredSite::Action {
                    queue: queue.try_into().ok()?,
                    region: assertion.deferral,
                });
                Some(Stmt::Emit(index, operands))
            }
            SourceStmt::SystemTask {
                task: task @ (sv::ir::SystemTask::Assert | sv::ir::SystemTask::AssertContinue),
                args,
                site,
                home,
                ..
            } => {
                let sv::ir::SystemTaskArg::Expr(test) = args.first()? else {
                    return None;
                };
                let condition = self.expr(test, None)?;
                // The passing and failing branches each consume the same
                // arguments once, including function output arguments.
                let prior = std::mem::replace(&mut self.calls.in_report, true);
                let celox_frontend_core::direct::Action::Emit(index, operands) =
                    super::direct_process::event(self, *task, args, site.as_ref(), home.as_ref())?
                else {
                    return None;
                };
                self.calls.in_report = prior;
                self.calls.observable = true;
                let pass = operands.iter().cloned().map(Stmt::Eval).collect();
                Some(Stmt::If(condition, pass, vec![Stmt::Emit(index, operands)]))
            }
            SourceStmt::SystemTask {
                task:
                    task @ (sv::ir::SystemTask::Readmem(format) | sv::ir::SystemTask::Sreadmem(format)),
                args,
                site,
                ..
            } if driver == Driver::Ff || self.comb_random => {
                let store = self.address_operand(|ctx| ctx.memory_load(
                    *format,
                    matches!(task, sv::ir::SystemTask::Sreadmem(_)),
                    args,
                    site.as_ref(),
                ))?;
                self.calls.observable = true;
                // A memory load is a blocking write, including on an edge.
                Some(if driver == Driver::Ff {
                    Stmt::Active(Box::new(store))
                } else {
                    store
                })
            }
            SourceStmt::SystemTask {
                task:
                    task @ (sv::ir::SystemTask::Display(_)
                    | sv::ir::SystemTask::Write(_)
                    | sv::ir::SystemTask::Severity(_)
                    | sv::ir::SystemTask::Finish
                    | sv::ir::SystemTask::Fatal),
                args,
                site,
                assertion,
                home,
            } if self.comb_random
                || driver == Driver::Ff
                || matches!(task, sv::ir::SystemTask::Finish | sv::ir::SystemTask::Fatal) =>
            {
                let celox_frontend_core::direct::Action::Emit(index, operands) =
                    super::direct_process::event(self, *task, args, site.as_ref(), home.as_ref())?
                else {
                    return None;
                };
                self.calls.observable = true;
                self.sites[index].assertion = assertion.clone();
                Some(Stmt::Emit(index, operands))
            }
            SourceStmt::Block { id, body } => {
                // A lexical disable is local to this activation. A disable
                // targeting another process requires its activation handle.
                self.named_blocks.push(*id);
                let prefix = body
                    .iter()
                    .take_while(|s| !procedural::stmt_may_jump(s, false))
                    .count();
                let stmts = self.body(body, driver)?;
                self.named_blocks.pop();
                Some(Stmt::Named(*id, prefix, stmts))
            }
            SourceStmt::DisableBlock(id) if self.named_blocks.contains(id) => {
                Some(Stmt::Disable(*id))
            }
            SourceStmt::Break => Some(Stmt::Break),
            SourceStmt::Continue => Some(Stmt::Continue),
            SourceStmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } if driver != Driver::Continuous => {
                let mut statements = Vec::with_capacity(init.len() + 1);
                for source in init {
                    let stmt = self.statement(source, driver)?;
                    // An iterator declared by this loop is private even if
                    // a surrounding named block exits before reaching it.
                    statements.push(
                        if driver == Driver::Comb && matches!(source, SourceStmt::Local { .. }) {
                            Stmt::Blocking(Box::new(stmt))
                        } else {
                            stmt
                        },
                    );
                }
                // Static combinational iteration proves coverage for slices
                // such as y[i]. Runtime loops re-read their test each time.
                if driver != Driver::Continuous
                    && matches!(kind, sv::ir::LoopKind::For)
                    && !procedural::stmts_may_jump(body, false)
                    && let Some(variable) = if driver == Driver::Ff {
                        self.clocked_loop_values(init, condition.as_ref(), step, body, 32)
                            .inspect(|v| self.unrolled += v.values.len())
                    } else {
                        self.loop_values(init, condition.as_ref(), step, body)
                    }
                {
                    let advance = self.body(step, driver)?;
                    for &value in &variable.values {
                        self.indices
                            .push((variable.name.clone(), variable.literal(value)?));
                        statements.extend(self.body(body, driver)?);
                        self.indices.pop();
                        statements.extend_from_slice(&advance);
                    }
                } else {
                    use celox_frontend_core::direct::LoopTest;
                    let test = self.loop_test(kind, condition.as_ref())?;
                    // An unconditional RTL loop with no exit cannot yield.
                    // Preserve the frontend's rejection before running it.
                    let unconditional = match &test {
                        LoopTest::Always => true,
                        LoopTest::Before(e) | LoopTest::After(e) => {
                            matches!(&e.op, Op::Const(v, m) if v.bits() != 0 && m.bits() == 0)
                        }
                        LoopTest::Repeat(_) => false,
                    };
                    if unconditional && !procedural::stmts_may_jump(body, false) {
                        return None;
                    }
                    let progress = if matches!(kind, sv::ir::LoopKind::For) {
                        self.loop_progress(init, condition.as_ref(), step, body)
                    } else {
                        None
                    };
                    statements.push(Stmt::Loop {
                        test: Box::new(test),
                        body: self.body(body, driver)?,
                        step: self.body(step, driver)?,
                        progress,
                    });
                }
                Some(Stmt::Block(statements))
            }
            SourceStmt::Local { name, init } if driver == Driver::Comb => {
                let (index, width) = self.target(name, driver)?;
                let var = self.variables.get(&SourceVarId(index as u32))?;
                let value = if let Some(init) = init {
                    self.assignment(name, init, driver)?.1
                } else {
                    let (v, m) = var.default_bits(self.four_state);
                    Expr {
                        width,
                        signed: var.signed,
                        op: Op::Const(v, m),
                    }
                };
                Some(Stmt::Assign(index, value))
            }
            SourceStmt::Assign {
                lhs: sv::ir::LValue::Ident(name),
                rhs,
                nonblocking,
            } if *nonblocking == (driver == Driver::Ff) => {
                let (index, rhs) = self.assignment(name, rhs, driver)?;
                Some(Stmt::Assign(index, rhs))
            }
            SourceStmt::Assign {
                lhs,
                rhs,
                nonblocking,
            } if *nonblocking == (driver == Driver::Ff) => {
                let width = self.target_width(lhs)?;
                let variable = self.variables.get(self.names.get(lhs.name())?)?;
                let value = if let Some(p) = floating::target_precision(variable, lhs, width) {
                    self.real_operand(rhs, p)?
                } else {
                    self.expr(rhs, Some(width))?
                };
                self.write(lhs, value, driver)
            }
            SourceStmt::AssignConcat {
                parts,
                rhs,
                nonblocking,
            } if *nonblocking == (driver == Driver::Ff) => self.write_concat(parts, rhs, driver),
            SourceStmt::If {
                condition,
                then_body,
                else_body,
            } => Some(Stmt::If(
                self.condition(condition)?,
                self.body(then_body, driver)?,
                self.body(else_body, driver)?,
            )),
            SourceStmt::Case {
                kind,
                selector,
                items,
                default,
            } => {
                let mut tail = self.body(default.as_deref().unwrap_or_default(), driver)?;
                let fold = driver == Driver::Comb
                    && self.four_state
                    && default.is_none()
                    && *kind == sv::ir::CaseKind::Exact;
                let conditions = self.case_conditions(*kind, selector, items, fold, Some)?;
                let guaranteed = fold
                    .then(|| self.guaranteed_match(&conditions, None, previous))
                    .flatten();
                for (index, (item, condition)) in items.iter().zip(conditions).enumerate().rev() {
                    let body = self.body(&item.body, driver)?;
                    // Keep earlier tests in source order, including calls.
                    if guaranteed == Some(index) {
                        tail = body;
                    } else {
                        tail = vec![Stmt::If(condition, body, tail)];
                    }
                }
                Some(Stmt::Block(tail))
            }
            _ => None,
        }
    }

    pub(super) fn case_conditions(
        &mut self,
        kind: sv::ir::CaseKind,
        selector: &SourceExpr,
        items: &[sv::ir::CaseItem],
        fold: bool,
        capture: impl FnOnce(Expr) -> Option<Expr>,
    ) -> Option<Vec<Expr>> {
        use sv::ir::{CaseKind, CaseLabel, InsideItem};
        if kind == CaseKind::Inside {
            let string = if self.is_string(selector) {
                Some(capture(self.string_value(selector)?)?)
            } else {
                None
            };
            return items
                .iter()
                .map(|item| {
                    let labels = item
                        .labels
                        .iter()
                        .map(|label| match label {
                            CaseLabel::Value(v) => InsideItem::Value(v.clone()),
                            CaseLabel::Range { low, high } => InsideItem::Range {
                                low: low.clone(),
                                high: high.clone(),
                            },
                        })
                        .collect::<Vec<_>>();
                    if let Some(value) = &string {
                        self.string_inside(value.clone(), &labels)
                    } else {
                        self.expr(
                            &SourceExpr::Inside {
                                expr: Box::new(selector.clone()),
                                items: labels,
                            },
                            None,
                        )
                    }
                })
                .collect();
        }
        // Wildcard case on real values is a diagnostic, as in the
        // combinational and clocked frontend paths.
        let mut precision = self.precision(selector);
        for label in items.iter().flat_map(|item| &item.labels) {
            if let CaseLabel::Value(value) = label {
                precision = real::common(precision, self.precision(value));
            }
        }
        let (selector, labels) = if let Some(p) = precision {
            if kind != CaseKind::Exact {
                return None;
            }
            let selector = self.real_operand(selector, p)?;
            let labels = items
                .iter()
                .map(|item| {
                    item.labels
                        .iter()
                        .map(|label| {
                            let CaseLabel::Value(value) = label else {
                                return None;
                            };
                            self.real_operand(value, p)
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .collect::<Option<Vec<_>>>()?;
            (selector, labels)
        } else {
            self.case_operands(selector, items, fold)?
        };
        let selector = capture(selector)?;
        let mut conditions = Vec::with_capacity(items.len());
        for labels in labels {
            let mut condition = None;
            for right in labels {
                let test = if let Some(precision) = precision {
                    predicate(
                        Op::Binary(
                            BinaryOp::Float {
                                op: celox_design::FloatBinaryOp::Eq,
                                precision,
                            },
                            Box::new(selector.clone()),
                            Box::new(right),
                        ),
                        1,
                    )
                } else if kind == CaseKind::Exact {
                    predicate(
                        Op::Binary(
                            BinaryOp::EqCase,
                            Box::new(selector.clone()),
                            Box::new(right),
                        ),
                        1,
                    )
                } else if kind == CaseKind::Z {
                    casez_match(selector.clone(), right)?
                } else {
                    // An unknown selector bit does not rule out a casex
                    // match. Reject only definite mismatches.
                    let wildcard = predicate(
                        Op::Binary(
                            BinaryOp::EqWildcard,
                            Box::new(selector.clone()),
                            Box::new(right),
                        ),
                        1,
                    );
                    let zero = Expr {
                        width: 1,
                        signed: false,
                        op: Op::Const(BigUint::default(), BigUint::default()),
                    };
                    predicate(
                        Op::Binary(BinaryOp::NeCase, Box::new(wildcard), Box::new(zero)),
                        1,
                    )
                };
                condition = Some(match condition {
                    None => test,
                    Some(previous) => predicate(
                        Op::Binary(BinaryOp::LogicOr, Box::new(previous), Box::new(test)),
                        1,
                    ),
                });
            }
            conditions.push(condition?);
        }
        Some(conditions)
    }

    pub(super) fn case_shape(
        &self,
        selector: &SourceExpr,
        items: &[sv::ir::CaseItem],
    ) -> Option<(usize, bool)> {
        let (mut width, mut signed) = self.natural(self.prepare(selector, true)?.as_ref())?;
        for label in items.iter().flat_map(|item| &item.labels) {
            let sv::ir::CaseLabel::Value(label) = label else {
                return None;
            };
            let (w, s) = self.natural(self.prepare(label, true)?.as_ref())?;
            width = width.max(w);
            signed &= s;
        }
        Some((width, signed))
    }

    fn case_operands(
        &mut self,
        selector: &SourceExpr,
        items: &[sv::ir::CaseItem],
        fold: bool,
    ) -> Option<(Expr, Vec<Vec<Expr>>)> {
        // IEEE 1800-2023 12.5: even the last label can make the first
        // comparison unsigned or widen its operands. Exact comparisons
        // preserve X/Z literals even in a two-state simulation.
        let selector = self.prepare(selector, true)?;
        let (mut width, mut signed) = self.natural(&selector)?;
        let mut labels = Vec::new();
        for label in items.iter().flat_map(|item| &item.labels) {
            let sv::ir::CaseLabel::Value(label) = label else {
                return None;
            };
            let label = self.prepare(label, true)?;
            let (w, s) = self.natural(&label)?;
            width = width.max(w);
            signed &= s;
            labels.push(label);
        }
        let mut operand = |expr: &SourceExpr| {
            if fold {
                self.fold_case_operand(expr, width, signed)
            } else {
                self.sized(expr, width, signed)
            }
        };
        let selector = operand(&selector)?;
        let mut labels = labels.into_iter();
        let mut arms = Vec::with_capacity(items.len());
        for item in items {
            arms.push(
                labels
                    .by_ref()
                    .take(item.labels.len())
                    .map(|label| operand(&label))
                    .collect::<Option<Vec<_>>>()?,
            );
        }
        Some((selector, arms))
    }

    pub(super) fn constant(&self, expr: &sv::ir::ConstExpr) -> Option<i128> {
        // Preserve each induction variable's width and signedness when
        // computing a packed offset, including in nested array loops.
        let mut expr = std::borrow::Cow::Borrowed(expr);
        for (name, value) in &self.indices {
            expr = std::borrow::Cow::Owned(expr.substitute(name, value));
        }
        sv::typecheck::eval_const_expr_with_types(&expr, self.constants, self.parameters)
    }

    fn natural(&self, expr: &SourceExpr) -> Option<(usize, bool)> {
        // A fixed-size conversion returns its unpacked expression, not
        // the 32-bit handle used to check the element count. Nested rows
        // contribute their complete width to the enclosing concatenation.
        // A real slice wraps the raw array in a singleton concatenation.
        let payload = match expr {
            SourceExpr::Concat(parts) if parts.len() == 1 => &parts[0],
            _ => expr,
        };
        if let SourceExpr::Call {
            callee: sv::ir::Callee::Object(op),
            args,
            ..
        } = payload
            && matches!(
                **op,
                sv::ir::ObjectOp::Container {
                    op: sv::ir::ContainerOp::Fixed { .. },
                    ..
                }
            )
            && let [_, Some(SourceExpr::Concat(parts))] = args.as_slice()
        {
            let width = parts
                .iter()
                .try_fold(0usize, |n, part| n.checked_add(self.natural(part)?.0))?;
            return Some((width, false));
        }
        if let SourceExpr::Call {
            callee: sv::ir::Callee::Subroutine(name),
            ..
        } = expr
        {
            return self.result_shape(name);
        }
        let width = sv_expr_natural_width(
            expr,
            self.variables,
            self.names,
            self.constants,
            self.parameters,
        )?;
        let signed =
            sv_expr_is_signed_with_parameters(expr, self.variables, self.names, self.parameters);
        (width > 0).then_some((width, signed))
    }

    /// A %t argument is self-determined before conversion to simulation
    /// ticks. Keep the analyzer's scale factor from widening arithmetic
    /// inside the argument. Real arguments already use their own precision.
    pub(super) fn with_format_module<T>(
        &mut self,
        f: impl FnOnce(&mut procedural::ProcModule<'_>) -> T,
    ) -> T {
        let tables = procedural::ModuleTables::new(self.module, SharedAlways::default());
        let mut pm = procedural::ProcModule::new(
            self.module,
            &tables,
            self.variables,
            self.names,
            self.constants,
            self.parameters,
            self.four_state,
            &mut self.diagnostic.warnings,
        );
        f(&mut pm)
    }

    pub(super) fn time_arguments(
        &mut self,
        template: Option<&str>,
        values: &mut [sv::ir::SystemTaskArg<SourceExpr>],
    ) -> Option<()> {
        if template.is_some_and(|t| {
            t.contains(['v', 'V'])
                && procedural::format_conversions(t)
                    .iter()
                    .any(|c| matches!(c, 'v' | 'V'))
        }) {
            return self.with_format_module(|pm| {
                procedural::prepare_format_operands(pm, template, values, None).ok()
            });
        }
        let Some(text) = template.filter(|t| ff::converts_time(t)) else {
            return Some(());
        };
        procedural::prepare_time_operands_with(
            Some(text),
            values,
            |expr| self.is_string(expr),
            |expr| {
                if self.precision(expr).is_none() {
                    self.natural(expr)
                } else {
                    None
                }
            },
        )
        .ok()
    }

    fn prepare<'a>(
        &self,
        expr: &'a SourceExpr,
        four_state: bool,
    ) -> Option<std::borrow::Cow<'a, SourceExpr>> {
        if !self.sampling.enabled
            && (self.module.subroutines().is_empty()
                || !procedural::expr_calls(expr, &mut |callee| {
                    matches!(callee, sv::ir::Callee::Subroutine(_))
                }))
        {
            return Some(expr_for_state_mode_with_patterns(expr, four_state, true));
        }
        let mut expanded = expr.clone();
        self.inline(&mut expanded, &mut Vec::new())?;
        if let std::borrow::Cow::Owned(rewritten) =
            expr_for_state_mode_with_patterns(&expanded, four_state, true)
        {
            expanded = rewritten;
        }
        Some(std::borrow::Cow::Owned(expanded))
    }

    pub(super) fn expr(&mut self, expr: &SourceExpr, target: Option<usize>) -> Option<Expr> {
        if matches!(expr, SourceExpr::Ident(name) if name == containers::FIXED_SOURCE) {
            return Some(Expr {
                width: target.unwrap_or(32),
                signed: false,
                op: Op::Container(
                    celox_frontend_core::direct::ContainerMethod::FixedSource,
                    0,
                    Vec::new(),
                ),
            });
        }
        let expr = self.prepare(expr, self.four_state)?;
        if let Some(p) = self.precision(&expr) {
            let value = self.real_value(&expr, p)?;
            return match target {
                Some(bits) => Some(real::integer(value, p, bits, true, true)),
                None => Some(value),
            };
        }
        let (natural, signed) = self.natural(&expr)?;
        let width = target.unwrap_or(natural);
        let result = self.sized(&expr, natural.max(width), signed)?;
        Some(resize(result, width, signed))
    }

    fn operand(&mut self, expr: &SourceExpr) -> Option<Expr> {
        let (width, signed) = self.natural(expr)?;
        self.sized(expr, width, signed)
    }

    fn concat(&mut self, parts: &[SourceExpr], count: usize, width: usize) -> Option<Expr> {
        let mut values = Vec::with_capacity(parts.len());
        for part in parts {
            if matches!(part, SourceExpr::RepeatConcat { count, .. } if self.constant(count) == Some(0))
            {
                continue;
            }
            values.push(self.operand(part)?);
        }
        let bits = values
            .iter()
            .try_fold(0usize, |sum, p| sum.checked_add(p.width))?
            .checked_mul(count)?;
        if bits == 0 {
            return None;
        }
        // Sign extension of a single bit repeats both its data and mask.
        // Keep the replication unsigned when sizing the enclosing expression.
        if count > 1
            && let [bit] = values.as_slice()
            && bit.width == 1
            && stateful::pure(bit)
        {
            let bit = values.pop()?;
            return Some(resize(resize(bit, bits, true), width, false));
        }
        let parts = if count == 1 {
            values
        } else {
            values
                .iter()
                .cycle()
                .take(values.len().checked_mul(count)?)
                .cloned()
                .collect()
        };
        Some(resize(
            Expr {
                width: bits,
                signed: false,
                op: Op::Concat(parts),
            },
            width,
            false,
        ))
    }

    fn logical(&mut self, expr: &SourceExpr) -> Option<Expr> {
        if let Some(p) = self.precision(expr) {
            return Some(real::boolean(self.real_value(expr, p)?, p));
        }
        let value = self.operand(expr)?;
        Some(if value.width == 1 {
            value
        } else {
            predicate(Op::Unary(UnaryOp::Or, Box::new(value)), 1)
        })
    }

    fn binary(
        &mut self,
        left: &SourceExpr,
        op: &sv::ir::BinaryOp,
        right: &SourceExpr,
        width: usize,
        signed: bool,
    ) -> Option<Expr> {
        use sv::ir::BinaryOp as Binary;
        if matches!(op, Binary::LogicAnd | Binary::LogicOr) {
            let left = self.logical(left)?;
            let right = self.logical(right)?;
            return Some(predicate(
                Op::Binary(
                    binary_op_from_sv(*op, false)?,
                    Box::new(left),
                    Box::new(right),
                ),
                width,
            ));
        }
        if matches!(
            op,
            Binary::Eq
                | Binary::Ne
                | Binary::EqCase
                | Binary::NeCase
                | Binary::EqWildcard
                | Binary::NeWildcard
                | Binary::Lt
                | Binary::Gt
                | Binary::Le
                | Binary::Ge
        ) {
            if let Some(p) = real::common(self.precision(left), self.precision(right)) {
                let (op, _) = floating::binary(*op)?;
                let left = self.real_operand(left, p)?;
                let right = self.real_operand(right, p)?;
                return Some(predicate(
                    Op::Binary(
                        BinaryOp::Float { op, precision: p },
                        Box::new(left),
                        Box::new(right),
                    ),
                    width,
                ));
            }
            let (lw, ls) = self.natural(left)?;
            let (rw, rs) = self.natural(right)?;
            let mut operand = |expr| self.sized(expr, lw.max(rw), ls && rs).map(Box::new);
            return Some(predicate(
                Op::Binary(
                    binary_op_from_sv(*op, ls && rs)?,
                    operand(left)?,
                    operand(right)?,
                ),
                width,
            ));
        }
        if *op == Binary::Pow {
            let (_, base_signed) = self.natural(left)?;
            let base = self.sized(left, width, signed && base_signed)?;
            let exponent = self.operand(right)?;
            return Some(Expr {
                width,
                signed,
                op: Op::Power(Box::new(base), Box::new(exponent)),
            });
        }
        let left = self.sized(left, width, signed)?;
        let right = if matches!(op, Binary::Shl | Binary::Shr | Binary::Sar) {
            self.operand(right)?
        } else {
            self.sized(right, width, signed)?
        };
        let op = binary_op_from_sv(*op, signed)?;
        let op = folded_arithmetic(op, &left, &right, width)
            .unwrap_or_else(|| Op::Binary(op, Box::new(left), Box::new(right)));
        Some(Expr { width, signed, op })
    }

    /// Pass the operation's common type down through context-determined
    /// operands. A comparison computes its own common type, while a shift
    /// count, condition, concatenand or reduction operand sizes itself.
    fn sized(&mut self, expr: &SourceExpr, width: usize, signed: bool) -> Option<Expr> {
        // Long sums recurse with only the frame for their binary operands.
        if let SourceExpr::Binary { left, op, right } = expr {
            return self.binary(left, op, right, width, signed);
        }
        self.non_binary(expr, width, signed)
    }

    fn non_binary(&mut self, expr: &SourceExpr, width: usize, signed: bool) -> Option<Expr> {
        let op = match expr {
            SourceExpr::Ident(name) => {
                let value = if let Some(&id) = self.names.get(name) {
                    if !self.calls.index_values.is_empty()
                        && let Some(value) = self.calls.index_values.get(&id)
                    {
                        return Some(resize(value.clone(), width, signed));
                    }
                    let var = self.variables.get(&id)?;
                    Expr {
                        width: var.width,
                        signed: var.signed,
                        op: Op::Read(id.0 as usize),
                    }
                } else {
                    let value = *self.constants.get(name)?;
                    let (width, signed) = self.parameters.get(name).copied().unwrap_or((32, false));
                    Expr {
                        width,
                        signed,
                        op: Op::Const(parameter_value_bits(value, width), BigUint::default()),
                    }
                };
                return Some(resize(value, width, signed));
            }
            SourceExpr::Literal(text) => {
                if let Some(fill) = unbased_fill_literal(text) {
                    let (value, mask) = unbased_fill_value(fill, width)?;
                    Op::Const(value, mask)
                } else {
                    let literal =
                        sv::typecheck::parse_integral_literal_for_width(text, Some(width))?;
                    let value = Expr {
                        width: literal.width,
                        signed: literal.signed,
                        op: Op::Const(literal.value, literal.mask),
                    };
                    return Some(resize(value, width, signed));
                }
            }
            SourceExpr::Unary { op, expr } => {
                if *op == sv::ir::UnaryOp::LogicNot && self.precision(expr).is_some() {
                    return Some(predicate(
                        Op::Unary(UnaryOp::LogicNot, Box::new(self.logical(expr)?)),
                        width,
                    ));
                }
                let op = unary_op_from_sv(*op)?;
                if matches!(
                    op,
                    UnaryOp::And | UnaryOp::Or | UnaryOp::Xor | UnaryOp::LogicNot
                ) {
                    let inner = self.operand(expr)?;
                    return Some(predicate(Op::Unary(op, Box::new(inner)), width));
                }
                let operand = Box::new(self.sized(expr, width, signed)?);
                if op == UnaryOp::Ident {
                    // Unary plus is arithmetic and propagates an unknown
                    // operand bit to the entire result.
                    let zero = Expr {
                        width,
                        signed,
                        op: Op::Const(BigUint::default(), BigUint::default()),
                    };
                    Op::Binary(BinaryOp::Add, operand, Box::new(zero))
                } else {
                    Op::Unary(op, operand)
                }
            }
            SourceExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Op::Mux(
                Box::new(self.logical(condition)?),
                Box::new(self.sized(then_expr, width, signed)?),
                Box::new(self.sized(else_expr, width, signed)?),
            ),
            SourceExpr::Select {
                expr,
                msb,
                lsb,
                signed: element_signed,
            } => {
                let value = self.read_select(expr, msb, lsb, *element_signed)?;
                return Some(resize(value, width, signed));
            }
            SourceExpr::Resize {
                expr,
                width: bits,
                signed: cast_signed,
            } => {
                // A flat array can be wider than a handle. Select its
                // elements from the complete captured value.
                if matches!(&**expr, SourceExpr::Ident(name) if name == containers::FIXED_SOURCE) {
                    return Some(resize(self.expr(expr, Some(*bits))?, width, signed));
                }
                if let Some(p) = self.precision(expr) {
                    let raw = self.real_value(expr, p)?;
                    return Some(resize(
                        real::integer(raw, p, *bits, *cast_signed, true),
                        width,
                        signed,
                    ));
                }
                let (natural, _) = self.natural(expr)?;
                let value = self.sized(expr, natural.max(*bits), *cast_signed)?;
                let cast = resize(value, *bits, *cast_signed);
                return Some(resize(cast, width, signed));
            }
            SourceExpr::Concat(parts) => return self.concat(parts, 1, width),
            SourceExpr::RepeatConcat { parts, count } => {
                return self.concat(parts, usize::try_from(self.constant(count)?).ok()?, width);
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::ElementConditional(layout),
                args,
                ..
            } => {
                let [
                    Some(SourceExpr::Mux {
                        condition,
                        then_expr,
                        else_expr,
                    }),
                ] = args.as_slice()
                else {
                    return None;
                };
                let value = Expr {
                    width: layout.width,
                    signed: false,
                    op: Op::ElementMux(
                        layout.as_ref().clone(),
                        Box::new(self.logical(condition)?),
                        Box::new(self.sized(then_expr, layout.width, false)?),
                        Box::new(self.sized(else_expr, layout.width, false)?),
                    ),
                };
                return Some(resize(value, width, signed));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::Stream(stream),
                args,
                ..
            } => {
                return Some(resize(self.stream(stream, args)?, width, signed));
            }
            SourceExpr::Call {
                callee:
                    sv::ir::Callee::Lookup {
                        width: bits,
                        signed: sign,
                    },
                args,
                ..
            } => {
                let mut values = Vec::with_capacity(args.len());
                let (first, rest) = args.split_first()?;
                values.push(self.operand(first.as_ref()?)?);
                let (default, pairs) = rest.split_last()?;
                let (pairs, []) = pairs.as_chunks::<2>() else {
                    return None;
                };
                let cast = |value: &SourceExpr| SourceExpr::Resize {
                    expr: Box::new(value.clone()),
                    width: *bits,
                    signed: *sign,
                };
                for [key, value] in pairs {
                    values.push(self.operand(key.as_ref()?)?);
                    values.push(self.sized(&cast(value.as_ref()?), *bits, *sign)?);
                }
                values.push(self.sized(&cast(default.as_ref()?), *bits, *sign)?);
                let lookup = Expr {
                    width: *bits,
                    signed: *sign,
                    op: Op::Lookup(values),
                };
                return Some(resize(lookup, width, signed));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::Checked { .. },
                ..
            } => {
                return Some(resize(self.checked_access(expr)?, width, signed));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::Subroutine(name),
                args,
                arg_order,
            } => {
                return Some(resize(self.invoke(name, args, arg_order)?, width, signed));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::Object(op),
                args,
                ..
            } => {
                return Some(resize(self.object(op, args)?, width, signed));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::String(op),
                args,
                ..
            } => {
                return Some(resize(self.string_method(op, args)?, width, signed));
            }
            SourceExpr::Inside { expr, items } if self.is_string(expr) => {
                let input = self.string_value(expr)?;
                return Some(resize(self.string_inside(input, items)?, width, false));
            }
            SourceExpr::Inside { expr, items } => {
                return Some(resize(self.inside(expr, items)?, width, false));
            }
            SourceExpr::Call {
                callee: sv::ir::Callee::System(function),
                args,
                ..
            } => {
                let result = match function {
                    sv::ir::SystemFunction::Bitstoreal
                    | sv::ir::SystemFunction::Bitstoshortreal => {
                        self.operand(args.first()?.as_ref()?)?
                    }
                    sv::ir::SystemFunction::DelayTicks { .. } => {
                        direct_process::control::delay_value(self, expr)?
                    }
                    sv::ir::SystemFunction::Rtoi
                    | sv::ir::SystemFunction::Realtobits
                    | sv::ir::SystemFunction::Shortrealtobits => {
                        self.real_conversion(*function, args)?
                    }
                    sv::ir::SystemFunction::Random | sv::ir::SystemFunction::DistUniform => {
                        self.uniform(args)?
                    }
                    sv::ir::SystemFunction::Urandom
                    | sv::ir::SystemFunction::UrandomRange
                    | sv::ir::SystemFunction::ScopeRandomize
                    | sv::ir::SystemFunction::ScopeRandomizeEnum => self.random(*function, args)?,
                    _ => self.bit_function(*function, args)?,
                };
                return Some(resize(result, width, signed));
            }
            _ => return None,
        };
        Some(Expr { width, signed, op })
    }

    /// Lower `selector inside { items }` directly (IEEE 1800-2023 11.4.13),
    /// applying the selector's width, signedness, and real precision to bounded
    /// range empty checks (`low <= high`) and memoizing impure self-determined
    /// subexpressions (and variable reads exposed to side effects) in
    /// `Op::Index` slots so context-sensitive arithmetic keeps its full
    /// comparison width while every side-effecting call evaluates at most once.
    fn inside(&mut self, selector: &SourceExpr, items: &[sv::ir::InsideItem]) -> Option<Expr> {
        let mut bound = Vec::new();
        let result = self.inside_with_bound(selector, items, &mut bound);
        for name in bound {
            if let Some(id) = self.names.remove(&name) {
                self.variables.remove(&id);
                self.calls.index_values.remove(&id);
            }
        }
        result
    }

    fn bind_inside_temp(
        &mut self,
        expr: &SourceExpr,
        slots: &mut usize,
        bound: &mut Vec<String>,
        capture_reads: bool,
    ) -> Option<SourceExpr> {
        let fp = self.precision(expr);
        let lowered = if let Some(p) = fp {
            self.real_value(expr, p)?
        } else {
            self.operand(expr)?
        };
        if matches!(lowered.op, Op::Const(..)) || (!capture_reads && stateful::pure(&lowered)) {
            return Some(expr.clone());
        }
        let mut id = SourceVarId(self.variables.len().try_into().ok()?);
        while self.variables.contains_key(&id) {
            id.0 = id.0.checked_add(1)?;
        }
        let name = format!("%inside_call@{}", id.0);
        let mut var =
            SvVariable::temporary(name.clone(), lowered.width, lowered.signed, self.four_state);
        var.float = fp;
        self.variables.insert(id, var);
        self.names.insert(name.clone(), id);
        let slot = *slots;
        *slots += 1;
        let memoized = Expr {
            width: lowered.width,
            signed: lowered.signed,
            op: Op::Index(Some(slot), Box::new(lowered)),
        };
        self.calls.index_values.insert(id, memoized);
        bound.push(name.clone());
        Some(SourceExpr::Ident(name))
    }

    /// Replace impure self-determined subexpressions (`Call`, `Select`, nested
    /// `Inside`) — and, when `capture_reads` is set, mutable variable reads —
    /// with temporary identifiers backed by `Op::Index(Some(slot), ..)` while
    /// leaving enclosing context-determined operators (`+`, `-`, etc.) intact
    /// so comparison sizing still propagates through them.
    fn capture_inside_calls(
        &mut self,
        expr: &SourceExpr,
        slots: &mut usize,
        bound: &mut Vec<String>,
        capture_reads: bool,
    ) -> Option<SourceExpr> {
        if !capture_reads && !procedural::expr_calls(expr, &mut |_| true) {
            return Some(expr.clone());
        }
        match expr {
            SourceExpr::Ident(name) => {
                if capture_reads
                    && self
                        .names
                        .get(name)
                        .is_some_and(|id| !self.calls.index_values.contains_key(id))
                {
                    self.bind_inside_temp(expr, slots, bound, true)
                } else {
                    Some(expr.clone())
                }
            }
            SourceExpr::Literal(_) => Some(expr.clone()),
            SourceExpr::Call { .. } | SourceExpr::Select { .. } | SourceExpr::Inside { .. } => {
                self.bind_inside_temp(expr, slots, bound, capture_reads)
            }
            SourceExpr::Resize {
                expr,
                width,
                signed,
            } => Some(SourceExpr::Resize {
                expr: Box::new(self.capture_inside_calls(expr, slots, bound, capture_reads)?),
                width: *width,
                signed: *signed,
            }),
            SourceExpr::Unary { op, expr } => Some(SourceExpr::Unary {
                op: *op,
                expr: Box::new(self.capture_inside_calls(expr, slots, bound, capture_reads)?),
            }),
            SourceExpr::Binary { left, op, right } => Some(SourceExpr::Binary {
                left: Box::new(self.capture_inside_calls(left, slots, bound, capture_reads)?),
                op: *op,
                right: Box::new(self.capture_inside_calls(right, slots, bound, capture_reads)?),
            }),
            SourceExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Some(SourceExpr::Mux {
                condition: Box::new(self.capture_inside_calls(
                    condition,
                    slots,
                    bound,
                    capture_reads,
                )?),
                then_expr: Box::new(self.capture_inside_calls(
                    then_expr,
                    slots,
                    bound,
                    capture_reads,
                )?),
                else_expr: Box::new(self.capture_inside_calls(
                    else_expr,
                    slots,
                    bound,
                    capture_reads,
                )?),
            }),
            SourceExpr::Concat(parts) => {
                let mut captured = Vec::with_capacity(parts.len());
                for part in parts {
                    captured.push(self.capture_inside_calls(part, slots, bound, capture_reads)?);
                }
                Some(SourceExpr::Concat(captured))
            }
            SourceExpr::RepeatConcat { count, parts } => {
                if self.constant(count) == Some(0) {
                    return Some(expr.clone());
                }
                let mut captured = Vec::with_capacity(parts.len());
                for part in parts {
                    captured.push(self.capture_inside_calls(part, slots, bound, capture_reads)?);
                }
                Some(SourceExpr::RepeatConcat {
                    count: count.clone(),
                    parts: captured,
                })
            }
        }
    }

    fn inside_with_bound(
        &mut self,
        selector: &SourceExpr,
        items: &[sv::ir::InsideItem],
        bound: &mut Vec<String>,
    ) -> Option<Expr> {
        use celox_design::{FloatBinaryOp as FB, FloatPrecision as FP};
        use sv::ir::InsideItem;

        if items.is_empty() {
            return Some(Expr {
                width: 1,
                signed: false,
                op: Op::Const(BigUint::default(), BigUint::default()),
            });
        }

        let has_calls = |e: &SourceExpr| procedural::expr_calls(e, &mut |_| true);
        let any_calls = has_calls(selector)
            || items.iter().any(|item| match item {
                InsideItem::Value(value) => has_calls(value),
                InsideItem::Range { low, high } => has_calls(low) || has_calls(high),
            });

        let mut slots = 0usize;
        let selector = self.capture_inside_calls(selector, &mut slots, bound, any_calls)?;
        let selector_slots = slots;
        let sel_fp = self.precision(&selector);

        let float_cmp = |op: FB, precision: FP, a: Expr, b: Expr| {
            predicate(
                Op::Binary(BinaryOp::Float { op, precision }, Box::new(a), Box::new(b)),
                1,
            )
        };
        let int_cmp =
            |op: BinaryOp, a: Expr, b: Expr| predicate(Op::Binary(op, Box::new(a), Box::new(b)), 1);
        let logic_and = |a: Expr, b: Expr| {
            predicate(Op::Binary(BinaryOp::LogicAnd, Box::new(a), Box::new(b)), 1)
        };

        let mut terms = Vec::with_capacity(items.len());
        for item in items {
            let term = match item {
                InsideItem::Value(value) => {
                    let val_fp = self.precision(value);
                    if let Some(p) = real::common(sel_fp, val_fp) {
                        let lhs = self.real_operand(&selector, p)?;
                        let rhs = self.real_operand(value, p)?;
                        float_cmp(FB::Eq, p, lhs, rhs)
                    } else {
                        let (ws, ss) = self.natural(&selector)?;
                        let (wv, sv) = self.natural(value)?;
                        let w = ws.max(wv);
                        let s = ss && sv;
                        let lhs = self.sized(&selector, w, s)?;
                        let rhs = self.sized(value, w, s)?;
                        int_cmp(BinaryOp::EqWildcard, lhs, rhs)
                    }
                }
                InsideItem::Range { low, high } => {
                    match (low.is_unbounded_endpoint(), high.is_unbounded_endpoint()) {
                        (true, true) => {
                            if let Some(p) = sel_fp {
                                let s = self.real_value(&selector, p)?;
                                float_cmp(FB::Eq, p, s.clone(), s)
                            } else {
                                let s = self.operand(&selector)?;
                                int_cmp(BinaryOp::Eq, s.clone(), s)
                            }
                        }
                        (false, true) => {
                            let lo_fp = self.precision(low);
                            if let Some(p) = real::common(sel_fp, lo_fp) {
                                let lhs = self.real_operand(&selector, p)?;
                                let rhs = self.real_operand(low, p)?;
                                float_cmp(FB::Ge, p, lhs, rhs)
                            } else {
                                let (ws, ss) = self.natural(&selector)?;
                                let (wl, sl) = self.natural(low)?;
                                let w = ws.max(wl);
                                let s = ss && sl;
                                let lhs = self.sized(&selector, w, s)?;
                                let rhs = self.sized(low, w, s)?;
                                int_cmp(if s { BinaryOp::GeS } else { BinaryOp::GeU }, lhs, rhs)
                            }
                        }
                        (true, false) => {
                            let hi_fp = self.precision(high);
                            if let Some(p) = real::common(sel_fp, hi_fp) {
                                let lhs = self.real_operand(&selector, p)?;
                                let rhs = self.real_operand(high, p)?;
                                float_cmp(FB::Le, p, lhs, rhs)
                            } else {
                                let (ws, ss) = self.natural(&selector)?;
                                let (wh, sh) = self.natural(high)?;
                                let w = ws.max(wh);
                                let s = ss && sh;
                                let lhs = self.sized(&selector, w, s)?;
                                let rhs = self.sized(high, w, s)?;
                                int_cmp(if s { BinaryOp::LeS } else { BinaryOp::LeU }, lhs, rhs)
                            }
                        }
                        (false, false) => {
                            let range_calls = has_calls(low) || has_calls(high);
                            let low =
                                self.capture_inside_calls(low, &mut slots, bound, range_calls)?;
                            let high =
                                self.capture_inside_calls(high, &mut slots, bound, range_calls)?;
                            let lo_fp = self.precision(&low);
                            let hi_fp = self.precision(&high);
                            if let Some(p_guard) = real::common(real::common(sel_fp, lo_fp), hi_fp)
                            {
                                let p_ge = real::common(sel_fp, lo_fp);
                                let p_le = real::common(sel_fp, hi_fp);
                                let (l_guard, ge_low) = if let Some(p) = p_ge {
                                    let l_guard = self.real_operand(&low, p_guard)?;
                                    let l_cmp = self.real_operand(&low, p)?;
                                    let s_cmp = self.real_operand(&selector, p)?;
                                    (l_guard, float_cmp(FB::Ge, p, s_cmp, l_cmp))
                                } else {
                                    let (ws, ss) = self.natural(&selector)?;
                                    let (wl, sl) = self.natural(&low)?;
                                    let (w, s) = (ws.max(wl), ss && sl);
                                    let l_raw = self.sized(&low, w, s)?;
                                    let l_guard = real::convert(l_raw.clone(), None, p_guard);
                                    let s_cmp = self.sized(&selector, w, s)?;
                                    let cmp = int_cmp(
                                        if s { BinaryOp::GeS } else { BinaryOp::GeU },
                                        s_cmp,
                                        l_raw,
                                    );
                                    (l_guard, cmp)
                                };
                                let (h_guard, le_high) = if let Some(p) = p_le {
                                    let h_guard = self.real_operand(&high, p_guard)?;
                                    let h_cmp = self.real_operand(&high, p)?;
                                    let s_cmp = self.real_operand(&selector, p)?;
                                    (h_guard, float_cmp(FB::Le, p, s_cmp, h_cmp))
                                } else {
                                    let (ws, ss) = self.natural(&selector)?;
                                    let (wh, sh) = self.natural(&high)?;
                                    let (w, s) = (ws.max(wh), ss && sh);
                                    let h_raw = self.sized(&high, w, s)?;
                                    let h_guard = real::convert(h_raw.clone(), None, p_guard);
                                    let s_cmp = self.sized(&selector, w, s)?;
                                    let cmp = int_cmp(
                                        if s { BinaryOp::LeS } else { BinaryOp::LeU },
                                        s_cmp,
                                        h_raw,
                                    );
                                    (h_guard, cmp)
                                };
                                let non_empty = float_cmp(FB::Le, p_guard, l_guard, h_guard);
                                logic_and(non_empty, logic_and(ge_low, le_high))
                            } else {
                                let (ws, ss) = self.natural(&selector)?;
                                let (wl, sl) = self.natural(&low)?;
                                let (wh, sh) = self.natural(&high)?;
                                let (w_ge, s_ge) = (ws.max(wl), ss && sl);
                                let (w_le, s_le) = (ws.max(wh), ss && sh);
                                let (w_all, s_all) = (ws.max(wl).max(wh), ss && sl && sh);
                                let l_guard = self.sized(&low, w_all, s_all)?;
                                let h_guard = self.sized(&high, w_all, s_all)?;
                                let l_cmp = self.sized(&low, w_ge, s_ge)?;
                                let h_cmp = self.sized(&high, w_le, s_le)?;
                                let s_ge_val = self.sized(&selector, w_ge, s_ge)?;
                                let s_le_val = self.sized(&selector, w_le, s_le)?;
                                let non_empty = int_cmp(
                                    if s_all { BinaryOp::LeS } else { BinaryOp::LeU },
                                    l_guard,
                                    h_guard,
                                );
                                let ge_low = int_cmp(
                                    if s_ge { BinaryOp::GeS } else { BinaryOp::GeU },
                                    s_ge_val,
                                    l_cmp,
                                );
                                let le_high = int_cmp(
                                    if s_le { BinaryOp::LeS } else { BinaryOp::LeU },
                                    s_le_val,
                                    h_cmp,
                                );
                                logic_and(non_empty, logic_and(ge_low, le_high))
                            }
                        }
                    }
                }
            };
            terms.push(term);
        }

        fn combine(terms: &mut impl Iterator<Item = Expr>, count: usize) -> Option<Expr> {
            match count {
                0 => None,
                1 => terms.next(),
                _ => {
                    let half = count / 2;
                    let left = combine(terms, half)?;
                    let right = combine(terms, count - half)?;
                    Some(predicate(
                        Op::Binary(BinaryOp::LogicOr, Box::new(left), Box::new(right)),
                        1,
                    ))
                }
            }
        }
        let count = terms.len();
        let mut result = combine(&mut terms.into_iter(), count)?;
        if selector_slots > 0 {
            // Evaluate selector once up front (preserving short-circuit and
            // source order of its own subexpressions) before any empty-range
            // guard or side-effecting item can short-circuit or mutate state.
            let one = Expr {
                width: 1,
                signed: false,
                op: Op::Const(BigUint::from(1u8), BigUint::default()),
            };
            let eval_sel = predicate(
                Op::Binary(
                    BinaryOp::LogicOr,
                    Box::new(self.logical(&selector)?),
                    Box::new(one),
                ),
                1,
            );
            result = logic_and(eval_sel, result);
        }
        Some(if slots > 0 {
            Expr {
                width: 1,
                signed: false,
                op: Op::Index(None, Box::new(result)),
            }
        } else {
            result
        })
    }
}

fn predicate(op: Op, width: usize) -> Expr {
    resize(
        Expr {
            width: 1,
            signed: false,
            op,
        },
        width,
        false,
    )
}

/// IEEE 1800-2023 12.5.1: `casez` treats `z` (payload 0, mask 1) in either
/// operand as don't-care, while `x` (payload 1, mask 1) matches literally.
fn casez_match(left: Expr, right: Expr) -> Option<Expr> {
    let width = left.width;
    if right.width != width {
        return None;
    }
    if width == 0 {
        return Some(Expr {
            width: 1,
            signed: false,
            op: Op::Const(BigUint::from(1u8), BigUint::default()),
        });
    }
    let all = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    if let (Op::Const(lv, lm), Op::Const(rv, rm)) = (&left.op, &right.op) {
        let (lv, lm) = (lv & &all, lm & &all);
        let (rv, rm) = (rv & &all, rm & &all);
        let lz = (&all ^ &lv) & &lm;
        let rz = (&all ^ &rv) & &rm;
        let care = &all ^ (lz | rz);
        let matched = ((lv ^ rv) | (lm ^ rm)) & care == BigUint::default();
        return Some(Expr {
            width: 1,
            signed: false,
            op: Op::Const(BigUint::from(u8::from(matched)), BigUint::default()),
        });
    }
    let both = width.checked_mul(2)?;
    let impure = !stateful::pure(&left) || !stateful::pure(&right);
    let mut slots = 0usize;
    let mut planes = |expr: Expr| -> (Expr, Expr, Option<BigUint>) {
        if let Op::Const(v, m) = &expr.op {
            let v = v & &all;
            let m = m & &all;
            let z = (&all ^ &v) & &m;
            let val = Expr {
                width,
                signed: false,
                op: Op::Const(v, BigUint::default()),
            };
            let mask = Expr {
                width,
                signed: false,
                op: Op::Const(m, BigUint::default()),
            };
            return (val, mask, Some(z));
        }
        let mut packed = Expr {
            width: both,
            signed: false,
            op: Op::Unary(UnaryOp::ToPlanes, Box::new(expr)),
        };
        if impure {
            packed = Expr {
                width: both,
                signed: false,
                op: Op::Index(Some(slots), Box::new(packed)),
            };
            slots += 1;
        }
        let val = Expr {
            width,
            signed: false,
            op: Op::Select(Box::new(packed.clone()), 0),
        };
        let mask = Expr {
            width,
            signed: false,
            op: Op::Select(Box::new(packed), width),
        };
        (val, mask, None)
    };
    let (lv, lm, lz_const) = planes(left);
    let (rv, rm, rz_const) = planes(right);
    let binary = |op, a: Expr, b: Expr| Expr {
        width,
        signed: false,
        op: Op::Binary(op, Box::new(a), Box::new(b)),
    };
    let not = |a: Expr| Expr {
        width,
        signed: false,
        op: Op::Unary(UnaryOp::BitNot, Box::new(a)),
    };
    let z_bits = |val: &Expr, mask: &Expr, z_const: Option<BigUint>| match z_const {
        Some(z) => Expr {
            width,
            signed: false,
            op: Op::Const(z, BigUint::default()),
        },
        None => binary(BinaryOp::And, not(val.clone()), mask.clone()),
    };
    let dont_care = binary(
        BinaryOp::Or,
        z_bits(&lv, &lm, lz_const),
        z_bits(&rv, &rm, rz_const),
    );
    let diff = binary(
        BinaryOp::Or,
        binary(BinaryOp::Xor, lv, rv),
        binary(BinaryOp::Xor, lm, rm),
    );
    let mismatch = binary(BinaryOp::And, diff, not(dont_care));
    let zero = Expr {
        width,
        signed: false,
        op: Op::Const(BigUint::default(), BigUint::default()),
    };
    // EqCase keeps unknown bits in nested subexpressions even in two-state
    // runs (for example, `4'b10x0` in a casez label).
    let result = predicate(
        Op::Binary(BinaryOp::EqCase, Box::new(mismatch), Box::new(zero)),
        1,
    );
    Some(if slots > 0 {
        Expr {
            width: 1,
            signed: false,
            op: Op::Index(None, Box::new(result)),
        }
    } else {
        result
    })
}

// Parameter-derived bounds often reach the binder as e.g. WIDTH / 8.
// Fold only sized, known words. Zero divisors need a runtime decision
// about two-state versus four-state results.
fn folded_arithmetic(op: BinaryOp, a: &Expr, b: &Expr, width: usize) -> Option<Op> {
    fn word(e: &Expr) -> Option<u64> {
        use num_traits::{ToPrimitive, Zero};
        if !(1..=64).contains(&e.width) {
            return None;
        }
        let operand = match &e.op {
            Op::Unary(UnaryOp::Ident, operand) => operand.as_ref(),
            _ => e,
        };
        let Op::Const(value, mask) = &operand.op else {
            return None;
        };
        if !(1..=64).contains(&operand.width)
            || !mask.is_zero()
            || value.bits() > operand.width as u64
        {
            return None;
        }
        let mut bits = value.to_u64()?;
        if e.signed && operand.width < e.width && value.bit((operand.width - 1) as u64) {
            bits |= u64::MAX << operand.width;
        }
        Some(bits & (u64::MAX >> (64 - e.width)))
    }
    if a.width != width {
        return None;
    }
    let (x, y) = (word(a)?, word(b)?);
    if y == 0
        && matches!(
            op,
            BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS
        )
    {
        return None;
    }
    let value = celox_sir::interp::alu_binary_u64(&op, x, y, a.width, b.width, width, a.signed);
    Some(Op::Const(value.into(), BigUint::default()))
}

pub(super) fn resize(value: Expr, width: usize, signed: bool) -> Expr {
    // A widening Ident uses its own signedness to extend its operand.
    // Reinterpreting the result must preserve that original extension.
    let keep_extension = signed != value.signed
        && matches!(&value.op, Op::Unary(UnaryOp::Ident, inner) if inner.width < value.width);
    if width == value.width && !keep_extension {
        Expr { signed, ..value }
    } else {
        Expr {
            width,
            signed,
            op: Op::Unary(UnaryOp::Ident, Box::new(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(source: &str) -> Option<Plan> {
        let ir = sv::analyze_source(source, Path::new("direct.sv")).unwrap();
        lower(&ir.modules()[0], true, Interpretation::Timed)?.schedule()
    }

    #[test]
    fn clocked_ownership_is_checked_per_lane_across_processes() {
        let source = "module Top(input logic clk, en, input logic [7:0] data,
                                  output logic [7:0] q);
                          always_ff @(posedge clk)
                              if (en) q[3:0] <= data[3:0]; else q[3:0] <= 0;
                          always_ff @(posedge clk) q[7:4] <= data[7:4];
                      endmodule";
        assert_eq!(plan(source).unwrap().ff.len(), 2);
        assert!(plan(&source.replace("q[7:4]", "q[6:3]")).is_none());
        assert!(plan(&source.replace("q[7:4]", "q")).is_none());
    }

    #[test]
    fn arithmetic_literals_fold_only_after_sizing_and_preserve_unknowns() {
        for (expression, width, expected) in [
            ("128 / 8", 32, Some(16u64)),
            ("(128 >> 3) - 1", 32, Some(15)),
            ("8'shf0 / 8'sd4", 8, Some(252)),
            ("8'shf0 >>> 2", 8, Some(252)),
            ("8'hfe + 8'h4", 8, Some(2)),
            ("8'hfe + 8'h4", 9, Some(258)),
            ("8'shfe + 8'sh4", 9, Some(2)),
            ("8'shfe + 8'h4", 9, Some(258)),
            ("64'hffff_ffff_ffff_ffff << 64", 64, Some(0)),
            ("8'd42 / 8'd0", 8, None),
            ("8'd42 % 8'd0", 8, None),
            ("8'b10z0_0000 >> 1", 8, None),
            ("8'd42 + 8'bx", 8, None),
        ] {
            let source = format!(
                "module Top(output wire [{}:0] q); assign q = {expression}; endmodule",
                width - 1
            );
            let plan = plan(&source).unwrap();
            let [Stmt::Assign(_, e)] = plan.comb.as_slice() else {
                panic!("{source}: {:?}", plan.comb)
            };
            assert_eq!(e.width, width);
            match (&e.op, expected) {
                (Op::Const(v, m), Some(n)) => {
                    assert_eq!((v, m), (&BigUint::from(n), &BigUint::default()), "{source}")
                }
                (Op::Binary(..), None) => {}
                (Op::Mux(_, _, otherwise), None)
                    if matches!(
                        otherwise.op,
                        Op::Binary(BinaryOp::DivU | BinaryOp::RemU, ..)
                    ) => {}
                _ => panic!("{source}: {:?}", e.op),
            }
        }
    }

    #[test]
    fn flat_rtl_uses_the_common_expression_width_and_both_event_controls() {
        let plan = plan(
            "module Top(input logic clk, rst_n, input logic signed [7:0] a, b,
                        output logic [8:0] y, q);
                always_comb y = a + b;
                always_ff @(posedge clk or negedge rst_n)
                    if (!rst_n) q <= '0; else q <= y;
             endmodule",
        )
        .unwrap();
        let [Stmt::Assign(_, expr)] = &plan.comb[..] else {
            panic!("one driver")
        };
        let Op::Binary(BinaryOp::Add, left, right) = &expr.op else {
            panic!("addition")
        };
        assert_eq!((expr.width, left.width, right.width), (9, 9, 9));
        assert!(left.signed && right.signed);
        assert_eq!(plan.ff.len(), 2);
        assert_eq!(plan.reset_clock_map.get(&1), Some(&0));
        assert_eq!(plan.variables[1].kind, DomainKind::ResetAsyncLow);
    }

    #[test]
    fn a_shared_async_reset_drives_each_clock_domain() {
        let plan = plan(
            "module Top(input logic clk_a, clk_b, rst_n, d, output logic a, b);
                always_ff @(posedge clk_a or negedge rst_n)
                    if (!rst_n) a <= 0; else a <= d;
                always_ff @(posedge clk_b or negedge rst_n)
                    if (!rst_n) b <= 0; else b <= d;
             endmodule",
        )
        .unwrap();
        assert_eq!(plan.reset_clock_map.get(&2), Some(&0));
        assert_eq!(plan.ff.iter().filter(|(event, _)| *event == 2).count(), 2);
    }

    #[test]
    fn dynamic_array_element_reads_and_writes_preserve_the_declared_dimensions() {
        let plan = plan(
            "module Top(input logic clk, input logic [1:0] idx, input logic [7:0] d,
                        output logic [7:0] y);
                logic [7:0] mem [0:3];
                always_ff @(posedge clk) mem[idx] <= d;
                assign y = mem[idx];
             endmodule",
        )
        .unwrap();
        let [Stmt::Store(index, _, 8, _)] = &plan.ff[0].1[..] else {
            panic!("array write {:?}", plan.ff);
        };
        assert_eq!(plan.variables[*index].array_dims, [4]);
        assert_eq!(plan.variables[*index].width, 32);
        assert!(matches!(
            &plan.comb[..],
            [Stmt::Assign(
                _,
                Expr {
                    op: Op::Slice(..),
                    width: 8,
                    ..
                }
            )]
        ));
    }

    #[test]
    fn direct_array_bounds_only_disappear_for_a_full_address_range() {
        for (left, high, full) in [(3, 1, true), (3, 2, false), (2, 1, false)] {
            let plan = plan(&format!(
                "module Top(input logic clk, d, input logic [{high}:0] addr, output logic q);
                   logic mem [{left}:0];
                   always_ff @(posedge clk) mem[addr] <= d;
                   assign q = mem[addr];
                 endmodule"
            ))
            .unwrap();
            let [Stmt::Store(_, write, 1, _)] = &plan.ff[0].1[..] else {
                panic!("{:?}", plan.ff)
            };
            let [
                Stmt::Assign(
                    _,
                    Expr {
                        op: Op::Slice(_, read),
                        ..
                    },
                ),
            ] = &plan.comb[..]
            else {
                panic!("{:?}", plan.comb)
            };
            let position = match &write.op {
                Op::ElementOffset(offset, 1, 0) => offset.as_ref(),
                _ => write,
            };
            for offset in [position, read.as_ref()] {
                assert_eq!(
                    matches!(offset.op, Op::Binary(BinaryOp::Sub, ..)),
                    full,
                    "{offset:?}"
                );
                if !full {
                    assert!(matches!(offset.op, Op::Mux(..)), "{offset:?}");
                }
            }
        }
    }

    #[test]
    fn parameter_slices_keep_negative_offsets_for_partial_reads() {
        let plan = plan(
            "module Top(input logic [2:0] idx, output logic [1:0] y);
                parameter logic [4:1] P = 4'h7;
                assign y = P[idx+:2];
             endmodule",
        )
        .unwrap();
        let [
            Stmt::Assign(
                _,
                Expr {
                    op: Op::Slice(_, offset),
                    ..
                },
            ),
        ] = &plan.comb[..]
        else {
            panic!("expected a dynamic parameter slice")
        };
        // With idx=0 the missing bit is below the selected parameter,
        // leaving P[1] at y[1].
        assert!(offset.signed);
    }

    #[test]
    fn indexed_part_selects_stop_at_the_unpacked_element_boundary() {
        let plan = plan(
            "module Top(input logic clk, input logic [2:0] idx, input logic [3:0] d,
                        output logic [3:0] y);
                logic [7:0] mem [2:0];
                always_ff @(posedge clk) mem[1][idx +: 4] <= d;
                assign y = mem[1][idx +: 4];
             endmodule",
        )
        .unwrap();
        let [
            Stmt::Assign(
                _,
                Expr {
                    op: Op::Slice(input, _),
                    ..
                },
            ),
        ] = &plan.comb[..]
        else {
            panic!("indexed read {:?}", plan.comb)
        };
        assert_eq!(input.width, 8);
        assert!(matches!(input.op, Op::Select(_, 8)));
        let [Stmt::Parallel(writes)] = &plan.ff[0].1[..] else {
            panic!("guarded writes {:?}", plan.ff)
        };
        assert_eq!(writes.len(), 4);
        assert!(writes.iter().all(|s| matches!(s, Stmt::If(..))));
    }

    #[test]
    fn procedural_blocks_keep_partial_stores_in_order() {
        let plan = plan(
            "module Top(input logic [7:0] a, input logic [2:0] pos, output logic [7:0] y);
                always_comb begin
                    y[7:4] = {2{a[1:0]}};
                    y[3:0] = a[pos +: 4];
                    y[pos] = a[2];
                end
             endmodule",
        )
        .unwrap();
        let [Stmt::Block(body)] = &plan.comb[..] else {
            panic!("one procedure")
        };
        assert!(matches!(
            &body[..],
            [
                Stmt::Store(_, _, 4, _),
                Stmt::Store(_, _, 4, _),
                Stmt::Store(_, _, 1, _)
            ]
        ));
    }

    #[test]
    fn simple_case_and_parallel_lvalues_are_bound_to_the_same_process() {
        let plan = plan(
            "module Top(input logic [1:0] sel, input logic [7:0] a, output logic [3:0] hi, lo);
                always_comb case (sel)
                    0, 1: {hi, lo} = a;
                    default: {lo, hi} = a;
                endcase
             endmodule",
        )
        .unwrap();
        assert_eq!(plan.comb.len(), 1);
    }

    #[test]
    fn exact_case_proves_coverage_only_with_distinct_four_state_labels() {
        let source = "module Top(input logic s, a, output logic y);
            always_comb case (s)
                1'b0: y = 0;
                1'b1: y = a;
                (1'bx | 1'b0): y = ~a;
                1'bz: y = 1;
            endcase
        endmodule";
        assert!(plan(source).is_some());
        assert!(plan(&source.replace("1'bz:", "1'bx:")).is_none());
        let selection = "module Top(input logic a, output logic y);
            always_comb case ({2'bz0}[1]) 1'bz: y = a; endcase
        endmodule";
        assert!(plan(selection).is_some());
        assert!(plan(&selection.replace("1'bz:", "1'bx:")).is_none());
    }

    #[test]
    fn exact_case_keeps_dynamic_labels_before_a_constant_match() {
        let bound = plan(
            "module Top(input logic s, a, output logic y);
            always_comb case (1'bx + 1'b0)
                s: y = a;
                1'bx: y = ~a;
            endcase
        endmodule",
        )
        .unwrap();
        let [Stmt::Block(body)] = &bound.comb[..] else {
            panic!("one case")
        };
        assert!(matches!(&body[..], [Stmt::If(_, yes, no)] if !yes.is_empty() && !no.is_empty()));
    }

    #[test]
    fn fixed_case_bits_require_all_values_of_the_remaining_input() {
        let source = "module Top(input bit s, output logic y);
            logic [2:0] tmp;
            always_comb begin
                tmp = {s, 2'bxz};
                case (tmp[2:1])
                    3'b00x: y = 0;
                    3'b01x: y = 1;
                endcase
            end
        endmodule";
        assert!(plan(source).is_some());
        assert!(plan(&source.replace("3'b01x", "3'b01z")).is_none());
        assert!(plan(&source.replace("input bit", "input logic")).is_none());
    }

    #[test]
    fn complementary_guards_require_a_single_two_state_bit() {
        let source = "module Top(input bit s, output logic y);
            always_comb begin
                if (s) y = 0;
                if (~s) y = 1;
            end
        endmodule";
        assert!(plan(source).is_some());
        assert!(plan(&source.replace("input bit", "input logic")).is_none());
        assert!(plan(&source.replace("input bit", "input bit [1:0]")).is_none());
    }

    #[test]
    fn case_uses_a_common_type_even_for_the_first_label() {
        use celox_frontend_core::direct::Action;
        let plan = plan(
            "module Top(input logic signed [3:0] x, output logic a, b);
                always_comb case (x)
                    8'shff: a = 1;
                    16'h00: a = 0;
                    default: a = 0;
                endcase
                initial begin
                    #1;
                    case (x)
                        8'shff: b = 1;
                        16'h00: b = 0;
                        default: b = 0;
                    endcase
                end
             endmodule",
        )
        .unwrap();
        let [Stmt::Block(body)] = &plan.comb[..] else {
            panic!("combinational case")
        };
        let [Stmt::If(comb, _, _)] = &body[..] else {
            panic!("first label")
        };
        let [
            Action::Delay(_),
            Action::Assign(slot, value),
            Action::IfFalse(timed, _),
            ..,
        ] = &plan.processes[0].actions[..]
        else {
            panic!("timed case must capture its selector before the first label")
        };
        assert_eq!((value.width, value.signed), (16, false));
        assert!(
            matches!(&timed.op, Op::Binary(_, left, _) if matches!(left.op, Op::Read(i) if i == *slot))
        );
        for test in [comb, timed] {
            let Op::Binary(BinaryOp::EqCase, left, right) = &test.op else {
                panic!("exact match")
            };
            assert_eq!((left.width, right.width), (16, 16));
            assert!(!left.signed && !right.signed);
        }
    }

    #[test]
    fn direct_comb_loop_requires_a_possible_exit() {
        for kind in ["while (1)", "forever"] {
            let source = format!(
                "module Top(output int y);
                always_comb begin y = 0; {kind} y++; end
            endmodule"
            );
            assert!(plan(&source).is_none());
        }
    }

    #[test]
    fn cached_logical_operands_require_the_callers_own_driver() {
        let source = "module Top(input logic a, b, output logic hit, y, z);
            function automatic logic mark(); hit = 1; return 1; endfunction
            always_comb begin
                hit = 0;
                y = a && mark();
                z = b || mark();
            end
        endmodule";
        let design = plan(source).unwrap();
        assert_eq!(design.functions.len(), 1);
        assert!(design.call_writes.is_empty());
        assert_eq!(design.comb.len(), 1);
        // Reusing the cached body in an independent driver would allow
        // the second caller to write hit without owning it.
        let conflict = source.replace("z = b", "end always_comb begin z = b");
        assert!(plan(&conflict).is_none());
    }

    #[test]
    fn continuous_static_calls_keep_partial_results_but_hide_scratch_storage() {
        let design = plan(
            "module Top(input logic en, input logic [3:0] d, output logic [7:0] q);
            function static logic [7:0] held(input logic update, input logic [3:0] value);
                logic [3:0] tmp;
                tmp = value ^ 4'hf;
                if (update) held[3:0] = tmp;
            endfunction
            assign q = held(en, d);
        endmodule",
        )
        .unwrap();
        let function = design.functions.values().next().unwrap();
        let result = function.result.unwrap();
        assert!(!function.locals.contains(&result));
        assert!(design.call_writes.contains(&result));
        let [Stmt::Assign(_, rhs)] = &design.comb[..] else {
            panic!("one driver")
        };
        let mut inputs = Vec::new();
        rhs.reads(&mut |slot| inputs.push(slot));
        inputs.sort_unstable();
        assert_eq!(inputs, [0, 1]);
    }

    #[test]
    fn fixed_select_owns_one_retained_function_result() {
        let source = "module Top(input logic en,input logic [3:0] d,output logic [7:0] q);
            function static logic [3:0] held(input logic e, input logic [3:0] x);
                if(e) held=x;
            endfunction
            assign q[7:4]=held(en,d);
            assign q[3:0]=d;
        endmodule";
        let design = plan(source).unwrap();
        let result = design.functions.values().next().unwrap().result.unwrap();
        assert!(design.call_writes.contains(&result));
        let shared = source.replace("q[3:0]=d", "q[3:0]=held(~en,d)");
        assert!(plan(&shared).is_none());
    }

    #[test]
    fn multiple_loops_resolve_the_same_nested_function_by_declaration() {
        let source = "module Top(input logic [3:0] a, output logic [3:0] y, z);
            function automatic logic inner(input logic b);
                if (b) return 0;
                return 1;
            endfunction
            function automatic logic outer(input logic b);
                if (b) return inner(b);
                return 1;
            endfunction
            always_comb begin
                for (int i = 0; i < 4; i++) y[i] = outer(a[i]);
                for (int j = 0; j < 4; j++) z[j] = outer(a[3-j]);
            end
        endmodule";
        let design = plan(source).expect("both loops cover every lane");
        assert_eq!(design.functions.len(), 2);
    }

    #[test]
    fn direct_comb_loop_covers_each_lane_with_a_function_result() {
        let source = "module Top(input logic [3:0] a, output logic [3:0] y);
                          function automatic logic invert(input logic b);
                              logic result;
                              if (b) result = 0;
                              else result = 1;
                              return result;
                          endfunction
                          always_comb begin
                              for (int i = 0; i < 4; i++) y[i] = invert(a[i]);
                          end
                      endmodule";
        let plan = plan(source).expect("the local loop covers all four bits");
        assert_eq!(plan.functions.len(), 1);
    }

    #[test]
    fn function_arguments_are_resized_before_evaluating_the_return() {
        let plan = plan(
            "module Top(input logic [3:0] x, output logic [7:0] y);
                function automatic logic [7:0] twice(input logic [7:0] n);
                    return n + n;
                endfunction
                assign y = twice(x) + 8'd1;
             endmodule",
        )
        .unwrap();
        let mut reads = Vec::new();
        plan.comb[0].visit(&mut |i| reads.push(i), &mut |_| {});
        assert_eq!(reads, [0, 0]);
    }

    #[test]
    fn a_signed_formal_preserves_zero_extension_of_an_unsigned_actual() {
        let plan = plan(
            "module Top(input logic [7:0] x, output logic [15:0] y);
                function automatic logic signed [15:0] pass_signed(input logic signed [15:0] n);
                    return n;
                endfunction
                assign y = pass_signed(x);
             endmodule",
        )
        .unwrap();
        let [Stmt::Assign(_, value)] = &plan.comb[..] else {
            panic!("one driver")
        };
        let Op::Unary(UnaryOp::Ident, extended) = &value.op else {
            panic!("expected a signed conversion after widening")
        };
        assert!(value.signed);
        assert_eq!(extended.width, 16);
        assert!(!extended.signed);
    }

    #[test]
    fn two_state_wildcard_patterns_retain_their_masks() {
        let source = "module Top(input logic [3:0] a, output logic y, z);
                          assign y = a inside {4'b11??};
                          assign z = a ==? 4'b11xz;
                      endmodule";
        let ir = sv::analyze_source(source, Path::new("wildcard.sv")).unwrap();
        let plan = lower(&ir.modules()[0], false, Interpretation::Rtl).unwrap();
        assert_eq!(plan.comb.len(), 2);
        for stmt in &plan.comb {
            let Stmt::Assign(
                _,
                Expr {
                    op: Op::Binary(BinaryOp::EqWildcard, _, pattern),
                    ..
                },
            ) = stmt
            else {
                panic!("expected a wildcard comparison")
            };
            assert!(matches!(&pattern.op, Op::Const(_, mask) if *mask == BigUint::from(3u8)));
        }
    }

    #[test]
    fn ff_locals_are_blocking_and_the_module_register_is_queued() {
        let plan = plan(
            "module Top(input logic clk, input logic [7:0] x, output logic q);
                always_ff @(posedge clk) begin
                    logic [7:0] t;
                    t = ~x;
                    q <= $onehot(t);
                end
             endmodule",
        )
        .unwrap();
        let body = &plan.ff[0].1;
        assert!(matches!(body.last(), Some(Stmt::Assign(2, _))));
        assert!(
            body[..body.len() - 1]
                .iter()
                .all(|s| matches!(s, Stmt::Blocking(_)))
        );
    }

    #[test]
    fn untimed_wildcards_allow_retention_but_reject_cycles_and_driver_conflicts() {
        let rtl = |body: &str| {
            let source = format!("module Top(input logic en, output logic a, b); {body} endmodule");
            let ir = sv::analyze_source(&source, Path::new("guards.sv")).unwrap();
            lower(&ir.modules()[0], true, Interpretation::Rtl)?.schedule()
        };
        let plan = rtl("always @* if (en) a = ~a; assign b = a;").unwrap();
        assert!(matches!(plan.comb[0], Stmt::OnChange(..)));
        assert!(rtl("always @* a = b; always @* b = a;").is_none());
        assert!(rtl("always @* a = en; always @* a = ~en;").is_none());
        assert!(rtl("always_comb if (en) a = b;").is_none());
    }

    #[test]
    fn controlled_gates_preserve_disabled_z_and_mos_data() {
        let source = "module Top(input wire d, en, output wire b, s, n);
                          bufif1 (b, d, en);
                          nmos (s, d, en);
                          notif0 (highz1, strong0) (n, d, en);
                      endmodule";
        let gates = plan(source).unwrap();
        let mut driven = Vec::new();
        for stmt in &gates.comb {
            let Stmt::Assign(
                _,
                Expr {
                    op: Op::Mux(enable, data, disabled),
                    ..
                },
            ) = stmt
            else {
                panic!("gate control {stmt:?}")
            };
            // A MOS switch first tests whether both outcomes float.
            let (data, disabled) = if let Op::Mux(_, on, off) = &disabled.op {
                assert!(
                    matches!(&data.op, Op::Const(v, m) if *v == BigUint::default() && *m == BigUint::from(1u8))
                );
                (on, off)
            } else {
                (data, disabled)
            };
            assert!(
                matches!(&disabled.op, Op::Const(v, m) if *v == BigUint::default() && *m == BigUint::from(1u8))
            );
            driven.push(&data.op);
            if driven.len() == 3 {
                // A highz1 driver releases its output through the enable.
                assert!(matches!(&enable.op, Op::Binary(BinaryOp::And, _, gate)
                    if matches!(gate.op, Op::Binary(BinaryOp::NeCase, ..))));
            }
        }
        assert!(matches!(
            driven.as_slice(),
            [
                Op::Binary(BinaryOp::And, ..),
                Op::Read(0),
                Op::Unary(UnaryOp::BitNot, _)
            ]
        ));
        let ir = sv::analyze_source(source, Path::new("gate.sv")).unwrap();
        let two_state = lower(&ir.modules()[0], false, Interpretation::Rtl).unwrap();
        assert_eq!(two_state.schedule().unwrap().comb.len(), 3);
    }

    #[test]
    fn gate_arrays_preserve_per_lane_controls_and_resolve_shared_drivers() {
        let gates = plan(
            "module Top(input wire [7:4] d, en, output wire [11:8] y, output wire [1:0] z);
                bufif1 g[3:0](y, d, en);
                notif0 h[1:0]({z[1], z[0]}, d[5:4], en[5:4]);
             endmodule",
        )
        .unwrap();
        let Stmt::Assign(
            _,
            Expr {
                op: Op::Concat(lanes),
                ..
            },
        ) = &gates.comb[0]
        else {
            panic!("controlled array {:?}", gates.comb)
        };
        assert_eq!(lanes.len(), 4);
        assert!(lanes.iter().all(|lane| matches!(&lane.op, Op::Mux(..))));
        for (gates, terms) in [
            ("bufif1 (y, d[0], en[0]); assign y = d[1];", 3),
            ("bufif1 g[1:0](y, d, en);", 4),
        ] {
            let source =
                format!("module Top(input wire [1:0] d, en, output wire y); {gates} endmodule");
            let resolved = plan(&source).unwrap_or_else(|| panic!("{gates}"));
            let [
                Stmt::Assign(
                    _,
                    Expr {
                        op: Op::Resolve(drives, values),
                        ..
                    },
                ),
            ] = resolved.comb.as_slice()
            else {
                panic!("{gates}: {:?}", resolved.comb);
            };
            // Each controlled driver contributes separate zero and one ranges.
            assert_eq!(drives.len(), terms, "{gates}");
            assert_eq!(values.len(), terms, "{gates}");
        }
        // A single assignment still cannot overlap itself in a concatenation.
        assert!(
            plan(
                "module Top(input wire [1:0] d, en, output wire y);
                        bufif1 g[1:0]({y, y}, d, en);
                     endmodule"
            )
            .is_none()
        );
    }

    #[test]
    fn static_wire_overlaps_are_resolved_before_scheduling_partial_drivers() {
        for net in ["wire", "wand", "wor"] {
            let source = format!(
                "module Top(input wire [39:0] a, input wire [111:0] b,
                                      output {net} [143:0] y);
                                    assign y[39:0] = a;
                                    assign y[143:32] = b;
                                  endmodule"
            );
            let ir = sv::analyze_source(&source, Path::new("parts.sv")).unwrap();
            for four in [true, false] {
                let scheduled = lower(&ir.modules()[0], four, Interpretation::Timed)
                    .unwrap()
                    .schedule()
                    .unwrap();
                let [Stmt::Assign(2, value)] = scheduled.comb.as_slice() else {
                    panic!("{net} {four}: {:?}", scheduled.comb);
                };
                assert_eq!(value.width, 144);
                assert_eq!(matches!(value.op, Op::Unary(UnaryOp::FromPlanes, _)), four);
            }
        }
    }

    #[test]
    fn parallel_wire_drivers_resolve_once_per_net() {
        let source = "module Top(input wire [3:0] a, b, c, output wire [3:0] y);
                         assign y = a;
                         assign y = b;
                         assign y = c;
                      endmodule";
        let four_state = plan(source).unwrap();
        let [Stmt::Assign(3, value)] = &four_state.comb[..] else {
            panic!("expected one resolved wire")
        };
        assert_eq!(value.width, 4);
        assert!(matches!(value.op, Op::Unary(UnaryOp::FromPlanes, _)));
        let ir = sv::analyze_source(source, Path::new("wire.sv")).unwrap();
        let two_state = lower(&ir.modules()[0], false, Interpretation::Rtl)
            .unwrap()
            .schedule()
            .unwrap();
        let [Stmt::Assign(3, value)] = &two_state.comb[..] else {
            panic!("expected one two-state wire")
        };
        assert!(matches!(value.op, Op::Binary(BinaryOp::And, ..)));
    }

    #[test]
    fn scalar_wire_pairs_honor_stronger_definite_levels() {
        let source = "module Top(input logic a, b, output wire y, z);
                         assign (weak0, supply1) y = a;
                         assign (strong0, strong1) y = b;
                         pullup (z);
                         buf (strong0, strong1) (z, a);
                      endmodule";
        for four_state in [true, false] {
            let ir = sv::analyze_source(source, Path::new("strength.sv")).unwrap();
            let plan = lower(&ir.modules()[0], four_state, Interpretation::Rtl)
                .unwrap()
                .schedule()
                .unwrap();
            assert_eq!(plan.comb.len(), 2);
            for stmt in plan.comb {
                let Stmt::Assign(
                    id,
                    Expr {
                        op: Op::Resolve(drives, values),
                        ..
                    },
                ) = stmt
                else {
                    panic!("expected strength resolution")
                };
                assert_eq!(values.len(), 2);
                let expected = match plan.variables[id].path[0].as_str() {
                    "y" => [(0, 3, 7), (0, 6, 6)],
                    "z" => [(0, 5, 5), (0, 6, 6)],
                    _ => unreachable!(),
                };
                assert_eq!(drives, expected);
            }
        }
        let highz = plan(
            "module Top(input wire a, output wire y);
                   assign (strong0, highz1) y = a;
             endmodule",
        )
        .unwrap();
        assert!(matches!(&highz.comb[..],
            [Stmt::Assign(_, Expr { op: Op::Resolve(drives, _), .. })] if drives == &[(0, 6, 0)]
        ));
    }

    #[test]
    fn simple_result_assignment_stays_inline_in_a_continuous_driver() {
        let design = plan(
            "module Top(input wire [2:0] a, output wire [1:0] w);
                function [1:0] f;
                    input [1:0] b;
                    f = ~b;
                endfunction
                assign w = f(a[1:0]);
             endmodule",
        )
        .unwrap();
        assert!(design.functions.is_empty());
    }

    #[test]
    fn ordinary_gate_array_can_share_a_scalar_wire() {
        let plan = plan(
            "module Top(input logic [1:0] d, output wire y);
                buf drivers[1:0](y, d);
             endmodule",
        )
        .unwrap();
        assert_eq!(plan.comb.len(), 1);
    }

    #[test]
    fn blocking_port_clock_commits_in_the_active_region() {
        let design = plan(
            "module Top(input wire clk, input logic a, output logic y);
                always @(posedge clk) y = a;
             endmodule",
        )
        .unwrap();
        let [(clock, body)] = design.ff.as_slice() else {
            panic!("one clock domain")
        };
        assert_eq!(*clock, 0);
        assert!(matches!(body.as_slice(), [Stmt::Active(_)]));
    }

    #[test]
    fn reject_unresolved_drivers_and_latches() {
        for source in [
            "module Top(input logic en, a, output logic y); always_comb if (en) y = a; endmodule",
            "module Top(input wire a, b, output uwire y); assign y = a; assign y = b; endmodule",
            "module Top(input wire a, b, output logic y); assign y = a; assign y = b; endmodule",
        ] {
            assert!(plan(source).is_none(), "{source}");
        }
    }

    #[test]
    fn pow_base_honors_enclosing_unsigned_context() {
        let source = "module Top(input logic signed [3:0] b, input logic [7:0] u,
                                  input logic signed [7:0] s,
                                  output logic [7:0] yu, output logic signed [7:0] ys);
                          assign yu = u + (b ** -32'sd1);
                          assign ys = s + (b ** -32'sd1);
                      endmodule";
        let lowered = plan(source).unwrap();
        let mut checked = 0;
        for stmt in &lowered.comb {
            let Stmt::Assign(
                id,
                Expr {
                    op: Op::Binary(BinaryOp::Add, _, rhs),
                    ..
                },
            ) = stmt
            else {
                panic!("{stmt:?}");
            };
            let Op::Power(base, exp) = &rhs.op else {
                panic!("{rhs:?}");
            };
            assert_eq!(base.width, 8);
            assert!(exp.signed);
            match lowered.variables[*id].path[0].as_str() {
                "yu" => assert!(!base.signed),
                "ys" => assert!(base.signed),
                other => panic!("unexpected target {other}"),
            }
            checked += 1;
        }
        assert_eq!(checked, 2);
    }

    #[test]
    fn isunknown_and_clog2_bind_impure_operand_once() {
        let source = "module Top(input logic x, output logic u, pu, output int c, pc);
                          int n;
                          function automatic int f();
                              n++;
                              return n;
                          endfunction
                          initial begin
                              u = $isunknown(f());
                              c = $clog2(f());
                              pu = $isunknown(x);
                              pc = $clog2(x);
                          end
                      endmodule";
        let lowered = plan(source).unwrap();
        let actions = &lowered.processes[0].actions;
        let by_name = |target: &str| {
            actions
                .iter()
                .find_map(|action| match action {
                    celox_frontend_core::direct::Action::Assign(id, expr)
                        if lowered.variables[*id].path[0] == target =>
                    {
                        Some(expr)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing assignment to {target}: {actions:?}"))
        };
        assert!(matches!(by_name("u").op, Op::Index(None, _)));
        assert!(matches!(by_name("c").op, Op::Index(None, _)));
        assert!(!matches!(by_name("pu").op, Op::Index(..)));
        assert!(!matches!(by_name("pc").op, Op::Index(..)));
    }

    #[test]
    fn mos_switch_propagates_and_attenuates_resolved_strength() {
        let source = "module Top(output wire out_nmos, out_rnmos);
                          wire n_wk, n_pu;
                          assign (weak0, weak1) n_wk = 1'b1;
                          assign (pull0, pull1) n_pu = 1'b1;
                          nmos g1(out_nmos, n_wk, 1'b1);
                          assign (pull0, pull1) out_nmos = 1'b0;
                          rnmos g2(out_rnmos, n_pu, 1'b1);
                          assign (pull0, pull1) out_rnmos = 1'b0;
                      endmodule";
        let lowered = plan(source).unwrap();
        let mut counts = HashMap::default();
        for stmt in &lowered.comb {
            if let Stmt::Assign(
                id,
                Expr {
                    op: Op::Resolve(drives, _),
                    ..
                },
            ) = stmt
            {
                counts.insert(lowered.variables[*id].path[0].as_str(), drives.len());
            }
        }
        // Non-resistive MOS emits 6 strength pairs + 1 assign = 13 drives;
        // resistive MOS emits 4 strength pairs + 1 assign = 9 drives.
        assert_eq!(counts.get("out_nmos"), Some(&13), "{counts:?}");
        assert_eq!(counts.get("out_rnmos"), Some(&9), "{counts:?}");
    }

    #[test]
    fn ff_past_gate_is_captured_before_body() {
        let source = "module Top(input logic clk, input bit [7:0] d, output bit [7:0] p);
                          bit en = 1'b1;
                          always_ff @(posedge clk) begin
                              p <= $past(d, 1, en);
                              en = 1'b0;
                          end
                      endmodule";
        let lowered = plan(source).unwrap();
        let [(_, body)] = lowered.ff.as_slice() else {
            panic!("{:?}", lowered.ff);
        };
        assert!(matches!(body.first(), Some(Stmt::Blocking(_))), "{body:?}");
        assert!(matches!(body.last(), Some(Stmt::If(..))), "{body:?}");
    }

    #[test]
    fn casez_uses_symmetric_z_match_not_wildcard() {
        let source = "module Top(input logic [3:0] s, output logic y);
                          always_comb begin
                              casez (s)
                                  4'b10x0: y = 1'b1;
                                  default: y = 1'b0;
                              endcase
                          end
                      endmodule";
        let lowered = plan(source).unwrap();
        let [Stmt::Block(body)] = lowered.comb.as_slice() else {
            panic!("{:?}", lowered.comb);
        };
        let [Stmt::If(cond, _, _)] = body.as_slice() else {
            panic!("{body:?}");
        };
        assert!(
            matches!(cond.op, Op::Binary(BinaryOp::EqCase, ..)),
            "{cond:?}"
        );
        // Constant-folded casez checks: x is not a wildcard; z on either side is.
        let c = |v: u8, m: u8| Expr {
            width: 4,
            signed: false,
            op: Op::Const(BigUint::from(v), BigUint::from(m)),
        };
        assert!(matches!(
            casez_match(c(0b1010, 0), c(0b1010, 0b0010)).unwrap().op,
            Op::Const(v, m) if v == BigUint::default() && m == BigUint::default()
        ));
        assert!(matches!(
            casez_match(c(0b1000, 0b0010), c(0b1010, 0)).unwrap().op,
            Op::Const(v, m) if v == BigUint::from(1u8) && m == BigUint::default()
        ));
        assert!(matches!(
            casez_match(c(0b1010, 0b0010), c(0b1010, 0b0010)).unwrap().op,
            Op::Const(v, m) if v == BigUint::from(1u8) && m == BigUint::default()
        ));
        // When either operand is impure, both non-constant operands must be
        // memoized in Op::Index slots so a side-effecting label cannot mutate
        // the selector between value and mask reads.
        fn collect_slots(expr: &Expr, out: &mut Vec<usize>) {
            match &expr.op {
                Op::Index(Some(slot), inner) => {
                    out.push(*slot);
                    collect_slots(inner, out);
                }
                Op::Unary(_, a) | Op::Index(None, a) | Op::Select(a, _) => collect_slots(a, out),
                Op::Binary(_, a, b) | Op::Slice(a, b) => {
                    collect_slots(a, out);
                    collect_slots(b, out);
                }
                _ => {}
            }
        }
        let pure_sel = Expr {
            width: 1,
            signed: false,
            op: Op::Read(0),
        };
        let impure_lbl = Expr {
            width: 1,
            signed: false,
            op: Op::Time(1),
        };
        let matched = casez_match(pure_sel, impure_lbl).unwrap();
        assert!(matches!(matched.op, Op::Index(None, _)), "{matched:?}");
        let mut slots = Vec::new();
        collect_slots(&matched, &mut slots);
        assert!(slots.contains(&0), "expected selector slot 0 in {slots:?}");
        assert!(slots.contains(&1), "expected label slot 1 in {slots:?}");
    }

    #[test]
    fn always_comb_and_latch_record_after_initials_targets() {
        let source = "module Top(input logic en, input logic [7:0] d, a,
                                  output logic [7:0] q, y, w);
                          always_latch if (en) q = d;
                          always_comb y = a + 8'd1;
                          assign w = a;
                      endmodule";
        let lowered = plan(source).unwrap();
        let names: HashSet<_> = lowered
            .after_initials
            .iter()
            .filter_map(|&i| lowered.variables[i].path.first().map(String::as_str))
            .collect();
        assert!(names.contains("q"), "{names:?}");
        assert!(names.contains("y"), "{names:?}");
        assert!(!names.contains("w"), "{names:?}");
    }

    #[test]
    fn inside_range_uses_selector_signedness_and_captures_impure_bounds() {
        // Unsigned selector with signed bounds must compare low <= high unsigned.
        let source = "module Top(input logic [3:0] x, output logic y);
                          always_comb y = (x inside {[4'sd7:4'sh8]});
                      endmodule";
        let lowered = plan(source).unwrap();
        let Stmt::Assign(_, expr) = &lowered.comb[0] else {
            panic!("{:?}", lowered.comb);
        };
        let Op::Binary(BinaryOp::LogicAnd, non_empty, _) = &expr.op else {
            panic!("{expr:?}");
        };
        assert!(
            matches!(non_empty.op, Op::Binary(BinaryOp::LeU, ..)),
            "expected unsigned LeU guard for unsigned selector, got {non_empty:?}"
        );

        // Impure range bound must be captured in an Op::Index scope so lo() runs once.
        let source = "module Top;
                          int c;
                          function automatic int lo();
                              c = c + 1;
                              return 0;
                          endfunction
                          logic r;
                          initial r = (5 inside {[lo():10]});
                      endmodule";
        let lowered = plan(source).unwrap();
        let process = &lowered.processes[0];
        let assign_expr = process
            .actions
            .iter()
            .find_map(|action| match action {
                celox_frontend_core::direct::Action::Assign(_, e) => Some(e),
                _ => None,
            })
            .expect("expected assignment in initial process");
        assert!(
            matches!(assign_expr.op, Op::Index(None, _)),
            "expected Op::Index scope around impure inside range, got {assign_expr:?}"
        );
    }

    #[test]
    fn inside_captures_impure_calls_preserving_comparison_sizing() {
        fn has_wide_add_with_index(expr: &Expr, width: usize) -> bool {
            match &expr.op {
                Op::Binary(BinaryOp::Add, lhs, rhs)
                    if expr.width == width
                        && (matches!(lhs.op, Op::Index(Some(_), _))
                            || matches!(
                                &lhs.op,
                                Op::Unary(UnaryOp::Ident, inner)
                                    if matches!(inner.op, Op::Index(Some(_), _))
                            )) =>
                {
                    let _ = rhs;
                    true
                }
                Op::Unary(_, a) | Op::Index(_, a) | Op::Select(a, _) => {
                    has_wide_add_with_index(a, width)
                }
                Op::Binary(_, a, b) | Op::Slice(a, b) => {
                    has_wide_add_with_index(a, width) || has_wide_add_with_index(b, width)
                }
                Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
                    has_wide_add_with_index(c, width)
                        || has_wide_add_with_index(a, width)
                        || has_wide_add_with_index(b, width)
                }
                _ => false,
            }
        }

        // Context-determined selector arithmetic must widen to the 16-bit item
        // width while still capturing the impure call in an Op::Index slot.
        let source = "module Top;
                          int c;
                          function automatic logic [7:0] f();
                              c = c + 1;
                              return 8'd1;
                          endfunction
                          logic r;
                          initial r = ((f() + 8'd255) inside {16'd256});
                      endmodule";
        let lowered = plan(source).unwrap();
        let assign_expr = lowered.processes[0]
            .actions
            .iter()
            .find_map(|action| match action {
                celox_frontend_core::direct::Action::Assign(_, e) => Some(e),
                _ => None,
            })
            .expect("expected assignment in initial process");
        assert!(
            matches!(assign_expr.op, Op::Index(None, _)),
            "expected Op::Index scope around impure inside selector, got {assign_expr:?}"
        );
        assert!(
            has_wide_add_with_index(assign_expr, 16),
            "expected 16-bit Add using memoized Op::Index call, got {assign_expr:?}"
        );

        // Same for context-determined arithmetic in a bounded range endpoint.
        let source = "module Top;
                          int c;
                          function automatic logic [7:0] lo();
                              c = c + 1;
                              return 8'd1;
                          endfunction
                          logic r;
                          initial r = (16'd256 inside {[lo() + 8'd255 : 16'd300]});
                      endmodule";
        let lowered = plan(source).unwrap();
        let assign_expr = lowered.processes[0]
            .actions
            .iter()
            .find_map(|action| match action {
                celox_frontend_core::direct::Action::Assign(_, e) => Some(e),
                _ => None,
            })
            .expect("expected assignment in initial process");
        assert!(
            matches!(assign_expr.op, Op::Index(None, _)),
            "expected Op::Index scope around impure inside bound, got {assign_expr:?}"
        );
        assert!(
            has_wide_add_with_index(assign_expr, 16),
            "expected 16-bit Add using memoized Op::Index bound call, got {assign_expr:?}"
        );
    }
}
