//! Lowering of one specialized module: its variables, ports and processes.

use super::*;

pub(super) mod clocked_values;

#[allow(clippy::too_many_arguments)]
pub(super) fn lower_module(
    module: std::borrow::Cow<'_, sv::ir::Module>,
    four_state: bool,
    implicit_nets_allowed: bool,
    ff_parts: bool,
    next_state: NextStateOptions<'_>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    force_signals: &[String],
    defparams: &[LoweredDefparam],
    level_lists: LevelLists<'_>,
    foreign_writes: &HashMap<String, hierarchy::ForeignWrites>,
    reflected_paths: &HashMap<String, sv::InterfaceMemberPath>,
    shared: SharedAlways<'_>,
    same_instance_aliased: &HashSet<String>,
    same_instance_alias_groups: &[Vec<String>],
    calls: Option<&mut recursion::CallGraph>,
) -> Result<LoweredSvModule, sv::AnalyzerError> {
    lower_module_with_overrides(
        module,
        &[],
        four_state,
        implicit_nets_allowed,
        ff_parts,
        next_state,
        warnings,
        force_signals,
        defparams,
        level_lists,
        foreign_writes,
        reflected_paths,
        shared,
        same_instance_aliased,
        same_instance_alias_groups,
        calls,
    )
}

fn has_host_request(
    module: &sv::ir::Module,
    body: &[sv::ir::Stmt],
    visited: &mut HashSet<String>,
    combinational: bool,
) -> bool {
    let mut found = false;
    let mut calls = Vec::new();
    for stmt in body {
        stmt.walk(&mut |stmt| {
            if !combinational && let sv::ir::Stmt::SystemTask { task, .. } = stmt {
                found |= task.is_host_request();
            }
            procedural::stmt_calls(stmt, &mut calls);
        });
    }
    if found {
        return true;
    }
    let mut seen_defaults = procedural::SeenDefaults::default();
    while let Some((callee, args)) = calls.pop() {
        match callee {
            sv::ir::Callee::System(function)
                if if combinational {
                    function.is_combinational_host_request()
                } else {
                    function.is_host_request()
                } =>
            {
                return true;
            }
            sv::ir::Callee::String(sv::ir::StringOp::Format { .. }) if !combinational => {
                return true;
            }
            sv::ir::Callee::Subroutine(name) => {
                let Some(subroutine) = module.subroutines().iter().find(|sub| sub.name == name)
                else {
                    module.check_carried(&name);
                    continue;
                };
                // Different calls can select different defaults, even when the
                // subroutine body has already been inspected.
                let omitted: Vec<_> = (0..subroutine.params.len())
                    .map(|position| matches!(args.get(position), None | Some(None)))
                    .collect();
                if visited.insert(format!("defaults:{name}:{omitted:?}")) {
                    procedural::default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                }
                if visited.insert(format!("body:{name}"))
                    && has_host_request(module, &subroutine.body, visited, combinational)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

pub(super) fn needs_host_request(
    module: &sv::ir::Module,
    body: &[sv::ir::Stmt],
    visited: &mut HashSet<String>,
) -> bool {
    has_host_request(module, body, visited, false)
}

pub(super) fn needs_combinational_host_request(
    module: &sv::ir::Module,
    body: &[sv::ir::Stmt],
    visited: &mut HashSet<String>,
) -> bool {
    has_host_request(module, body, visited, true)
}

/// Explicit event lists that must retain a process even when they cover all
/// the inputs of the body. A host request such as `$strobe` needs a scheduled
/// continuation (21.2.2), and several ordinary procedures may write the same
/// variable (6.5). They are not competing combinational definitions.
pub(super) fn required_level_processes(
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
) -> HashSet<usize> {
    let mut required = HashSet::default();
    let mut lists = HashMap::default();
    for (index, process) in module.initial_processes().iter().enumerate() {
        if let Some((_, body)) = process.level_sensitive() {
            if needs_host_request(module, body, &mut HashSet::default()) {
                required.insert(process.creation_order());
            } else {
                lists.insert(index, process.creation_order());
            }
        }
    }
    if lists.is_empty() {
        return required;
    }
    for writes in drivers.writes.values() {
        let mut writers = writes.iter().filter_map(|write| write.local);
        if writers
            .next()
            .is_none_or(|first| writers.all(|other| other == first))
        {
            continue;
        }
        for write in writes {
            let Some(&order) = write.initial.and_then(|index| lists.get(&index)) else {
                continue;
            };
            if !required.contains(&order)
                && writes.iter().any(|other| {
                    other.local.is_some()
                        && other.local != write.local
                        && net_driver_ranges_overlap(
                            write.range.or(write.element),
                            other.range.or(other.element),
                        )
                })
            {
                required.insert(order);
            }
        }
    }
    required
}

/// An edge signal's role and the clock of the declaring process. Keep these
/// together when host requests move a process out of the retained FF list.
pub(super) struct FfEventRole {
    pub(super) signal: String,
    pub(super) kind: DomainKind,
    pub(super) clock: String,
    pub(super) clock_kind: DomainKind,
}

/// Storage shared by both execution paths, before adding the private
/// slots and controls used by the scheduled kernels.
#[derive(Clone)]
pub(super) struct Declarations {
    pub(super) package_variables: Vec<(SourceVarId, String, String)>,
    pub(super) next_id: SourceVarId,
    pub(super) variables: HashMap<SourceVarId, SvVariable>,
    pub(super) name_to_id: VariableNames,
    pub(super) port_order: Vec<SourceVarId>,
    pub(super) initial_memory_values: Vec<InitialStateValue<SourceVarId>>,
}

// The analyzer splits scalar unpacked structures into their member
// signals. The parent declaration carries type information only.
// A fixed array can carry the same nominal element type, even when
// its entire storage is a single container handle (7.4.2, 23.6).
pub(super) fn is_structure_parent(ty: &sv::ir::Type) -> bool {
    ty.structure_identity().is_some() && ty.unpacked_ranges().is_empty() && ty.container().is_none()
}

// The direct image provides each element's implicit initial value (X for
// four-state logic, zero in two-state storage). Its scheduled continuation
// inherits the live image. Only an independent scheduled start needs these
// defaults expanded into three integers as wide as the entire memory.
// Nets start at Z and a union can inherit a member's default.
fn needs_default(variable: &SvVariable, net: bool, implicit_defaults: bool) -> bool {
    net || variable.union_default.is_some() || (!implicit_defaults && variable.is_4state)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DeclarationMode {
    Direct,
    Scheduled,
}

pub(super) fn declare_variables(
    module: &sv::ir::Module,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
    reflected_paths: &HashMap<String, sv::InterfaceMemberPath>,
    mode: DeclarationMode,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) -> Result<Declarations, sv::AnalyzerError> {
    let implicit_defaults = mode != DeclarationMode::Scheduled;
    let mut package_variables = Vec::new();
    let mut next_id = SourceVarId::default();
    let mut variables = HashMap::default();
    let mut name_to_id = VariableNames::of(module);
    let mut port_order = Vec::new();
    let mut initial_memory_values = Vec::new();

    for port in module.ports() {
        if is_structure_parent(port.r#type()) {
            continue;
        }
        if name_to_id.contains_key(port.name()) {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "duplicate port name `{}`",
                port.name()
            )));
        }
        let id = next_var_id(&mut next_id);
        let type_info = signal_type_from_sv(port.r#type(), constants, parameter_types)?;
        let path = vec![port.name().to_string()];
        let kind = signal_kind_from_port_direction(port.direction())?;
        let variable = SvVariable {
            float: type_info.float,

            value_kind: type_info.value_kind,
            path,
            width: type_info.width,
            signed: type_info.signed,
            is_4state: type_info.is_4state,
            is_unpacked_struct: type_info.is_unpacked_struct,
            embedded_strings: type_info.embedded_strings,
            union_default: type_info.union_default,
            packed_ranges: type_info.packed_ranges,
            array_dims: type_info.array_dims,
            unpacked_ranges: type_info.unpacked_ranges,
            domain_kind: DomainKind::Other,
            kind,
            type_kind: type_info.type_kind,
            source: None,
            hidden: false,
            force_control: None,
            sampled_from: None,
            history_of: None,
            activation_scratch: false,
        };
        name_to_id.insert(port.name().to_string(), id);
        port_order.push(id);
        if let Some(default) = port.default() {
            if !variable.array_dims.is_empty() {
                warnings.push((
                    crate::FrontendWarningKind::UnpackedPortDefault {
                        module: module.name().to_string(),
                        port: port.name().to_string(),
                    },
                    port.site().cloned(),
                ));
            }
            let literal = sv::typecheck::context_size_const_integral_literal(
                default,
                constants,
                parameter_types,
                type_info.width,
                type_info.signed,
            )
            .ok_or_else(|| {
                sv::AnalyzerError::Unsupported(format!(
                    "nonconstant input port default `{}`",
                    port.name()
                ))
            })?;
            initial_memory_values.push(InitialStateValue {
                address: id,
                data: InitialStateData::Packed {
                    value: literal.value,
                    mask: literal.mask,
                    written_mask: (BigUint::from(1u8) << type_info.width) - BigUint::from(1u8),
                },
            });
        } else if port.direction() != sv::ir::PortDirection::Ref
            && needs_default(&variable, port.is_net(), implicit_defaults)
        {
            let written_mask = (BigUint::from(1u8) << type_info.width) - BigUint::from(1u8);
            let (value, mask) = if port.is_net() {
                (BigUint::default(), written_mask.clone())
            } else {
                variable.default_bits(true)
            };
            initial_memory_values.push(InitialStateValue {
                address: id,
                data: InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                },
            });
        }
        variables.insert(id, variable);
    }

    for signal in module.signals() {
        if is_structure_parent(signal.r#type()) {
            continue;
        }
        if name_to_id.contains_key(signal.name()) {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "duplicate port or signal name `{}`",
                signal.name()
            )));
        }
        let id = next_var_id(&mut next_id);
        let type_info = signal_type_from_sv(signal.r#type(), constants, parameter_types)?;
        let path = vec![signal.name().to_string()];
        // A package variable is the package's object, not the module's.
        if let Some((package, variable)) = signal.package_variable() {
            package_variables.push((id, package.to_string(), variable.to_string()));
        }
        let variable = SvVariable {
            float: type_info.float,

            value_kind: type_info.value_kind,
            path,
            width: type_info.width,
            signed: type_info.signed,
            is_4state: type_info.is_4state,
            is_unpacked_struct: type_info.is_unpacked_struct,
            embedded_strings: type_info.embedded_strings,
            union_default: type_info.union_default,
            packed_ranges: type_info.packed_ranges,
            array_dims: type_info.array_dims,
            unpacked_ranges: type_info.unpacked_ranges,
            domain_kind: DomainKind::Other,
            kind: VariableKind::Variable,
            type_kind: type_info.type_kind,
            source: None,
            hidden: false,
            force_control: None,
            sampled_from: None,
            history_of: None,
            activation_scratch: false,
        };
        name_to_id.insert(signal.name().to_string(), id);
        // The package's object, or the other instance's, has its own
        // default value.
        if needs_default(&variable, signal.is_net(), implicit_defaults)
            && signal.package_variable().is_none()
            && signal.hierarchical().is_none()
        {
            let written_mask = (BigUint::from(1u8) << type_info.width) - BigUint::from(1u8);
            let (value, mask) = if signal.is_net() {
                (BigUint::default(), written_mask.clone())
            } else {
                variable.default_bits(true)
            };
            initial_memory_values.push(InitialStateValue {
                address: id,
                data: InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                },
            });
        }
        variables.insert(id, variable);
    }

    // Retain integral parameters for external observation, without adding them
    // to name_to_id: HDL expressions must still fold parameter references as
    // constants rather than introduce runtime loads.
    // Interface declarations are flattened into imported symbols, rather
    // than authored module parameters. Retain their instance-local values as
    // well; package imports remain owned by their package (IEEE 37.10).
    let interface_parameters = module
        .imported_parameters()
        .iter()
        .filter(|parameter| restore_interface_path(parameter.name(), reflected_paths).is_some());
    for parameter in module.parameters().iter().chain(interface_parameters) {
        let Some(width) = parameter.resolved_width().filter(|width| *width > 0) else {
            continue;
        };
        let signed = parameter.resolved_signed().unwrap_or(false);
        let expr = parameter.value().cloned().or_else(|| {
            constants
                .get(parameter.name())
                .copied()
                .map(const_expr_from_i128)
        });
        let Some(literal) = expr.and_then(|expr| {
            sv::typecheck::context_size_const_integral_literal(
                &expr,
                constants,
                parameter_types,
                width,
                signed,
            )
        }) else {
            continue;
        };
        let id = next_var_id(&mut next_id);
        let written_mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
        initial_memory_values.push(InitialStateValue {
            address: id,
            data: InitialStateData::Packed {
                value: literal.value,
                mask: literal.mask,
                written_mask,
            },
        });
        variables.insert(
            id,
            SvVariable {
                float: None,

                value_kind: celox_design::ValueKind::Bits,
                path: vec![parameter.name().to_string()],
                width,
                signed,
                is_4state: true,
                is_unpacked_struct: false,
                embedded_strings: None,
                union_default: None,
                packed_ranges: vec![(width as i128 - 1, 0)],
                array_dims: Vec::new(),
                unpacked_ranges: Vec::new(),
                domain_kind: DomainKind::Other,
                kind: VariableKind::Parameter,
                type_kind: PortTypeKind::Logic,
                source: None,
                hidden: false,
                force_control: None,
                sampled_from: None,
                history_of: None,
                activation_scratch: false,
            },
        );
    }

    // The hidden variables a procedural force of a variable or net of the
    // module declares (IEEE 1800-2023 10.6.2).
    let mut forced_arrays: Vec<(String, usize)> = Vec::new();
    for signal in module.signals() {
        let Some(control) = signal.force_control() else {
            continue;
        };
        // The hold of a target of another instance holds the writes of its
        // own module; a write of the forcing module ends it there.
        let foreign = signal.hierarchical().is_some();
        if mode != DeclarationMode::Direct && foreign && control.role == sv::ir::ForceRole::Hold {
            continue;
        }
        let (Some(&id), Some(&target)) = (
            name_to_id.get(signal.name()),
            name_to_id.get(&control.target),
        ) else {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "force of `{}`, which has no storage of its own",
                control.target
            )));
        };
        // Not hidden: a change of a control wakes what depends on it, such
        // as the drivers of the target when it is released.
        let variable = variables.get_mut(&id).expect("a signal has a variable");
        variable.force_control = Some(ForceSlot {
            target,
            role: match control.role {
                sv::ir::ForceRole::Enable => ForceSlotRole::Enable,
                sv::ir::ForceRole::Value => ForceSlotRole::Value,
                sv::ir::ForceRole::Hold => ForceSlotRole::Hold,
            },
            procedural: true,
            foreign,
            stored: control.stored,
        });
        if foreign && control.role == sv::ir::ForceRole::Hold {
            continue;
        }
        // Report the size of controls for forced unpacked arrays. A
        // force of one element can require controls for the whole memory.
        let width = variable.width;
        let target = &variables[&target];
        if target.array_dims.is_empty() {
            continue;
        }
        let array = target.path.join(".");
        match forced_arrays.iter_mut().find(|(name, _)| *name == array) {
            Some((_, bits)) => *bits += width,
            None => forced_arrays.push((array, width)),
        }
    }
    forced_arrays.sort();
    for (array, bits) in forced_arrays {
        warnings.push((
            crate::FrontendWarningKind::ForcedArray {
                module: module.name().to_owned(),
                array,
                bits,
            },
            None,
        ));
    }

    Ok(Declarations {
        package_variables,
        next_id,
        variables,
        name_to_id,
        port_order,
        initial_memory_values,
    })
}

/// `ff_parts` additionally keeps every `always_ff` process as an
/// independently evaluated part, for lane-partitioned builds.
#[allow(clippy::too_many_arguments)]
fn lower_module_with_overrides(
    module: std::borrow::Cow<'_, sv::ir::Module>,
    parameter_overrides: &[LoweredSvParameterOverride],
    four_state: bool,
    implicit_nets_allowed: bool,
    ff_parts: bool,
    next_state: NextStateOptions<'_>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
    force_signals: &[String],
    defparams: &[LoweredDefparam],
    level_lists: LevelLists<'_>,
    foreign_writes: &HashMap<String, hierarchy::ForeignWrites>,
    reflected_paths: &HashMap<String, sv::InterfaceMemberPath>,
    shared: SharedAlways<'_>,
    same_instance_aliased: &HashSet<String>,
    same_instance_alias_groups: &[Vec<String>],
    mut calls: Option<&mut recursion::CallGraph>,
) -> Result<LoweredSvModule, sv::AnalyzerError> {
    let parameter_types = module_parameter_types(&module);
    let constants = module_constants_with_overrides(&module, parameter_overrides);
    // The module's processes are rewritten in place when the lowering owns
    // the module; a shared module is copied for the first rewrite.
    let (mut module, clocked) = clocked_values::prepare(module)?;
    if let LevelLists::Lowered { demoted } = level_lists
        && module.comb_processes().iter().any(|process| {
            process.kind() == sv::ir::CombProcessKind::AlwaysStar
                && demoted.contains(&process.creation_order())
        })
    {
        module = std::borrow::Cow::Owned(
            module
                .into_owned()
                .run_comb_processes_as_processes(!four_state, |_, process| {
                    demoted.contains(&process.creation_order())
                }),
        );
    }
    let sharing = share_always_variables(
        &module,
        &constants,
        &parameter_types,
        four_state,
        shared,
        warnings,
    );
    let shared_process_variables = match sharing {
        Some((shared_module, names)) => {
            module = std::borrow::Cow::Owned(shared_module);
            Some(names)
        }
        None => None,
    };
    let shared_process_variables = shared_process_variables.as_ref();
    let level = always_star_processes_sharing_edge_variables(
        &module,
        &constants,
        &parameter_types,
        foreign_writes,
    );
    if !level.is_empty() {
        module = std::borrow::Cow::Owned(
            module
                .into_owned()
                .run_comb_processes_as_processes(!four_state, |_, p| {
                    level.contains(&p.process_id())
                }),
        );
    }
    // The rewrites below change processes only. Use the same module tables
    // to identify observable writers and to publish their assignments.
    let tables = procedural::ModuleTables::new(&module, shared);
    let waits = waiting_edges(
        &module,
        &constants,
        &parameter_types,
        foreign_writes,
        &tables,
        EdgeStorage::Shared,
    );
    if !waits.is_empty() {
        module = std::borrow::Cow::Owned(
            module
                .into_owned()
                .run_edge_processes_as_processes(|p| waits.contains(&p.process_id())),
        );
    }
    let module: &sv::ir::Module = &module;
    let mut ff_event_roles = Vec::new();
    for process in module.ff_processes() {
        let clock = clock_event_from_ff_process(process)
            .ok_or_else(|| sv::AnalyzerError::Unsupported("always_ff event control".into()))?;
        for event in process.events() {
            let kind = match (event.signal() == clock.signal(), event.edge()) {
                (true, sv::ir::FfEdge::Pos) => DomainKind::ClockPosedge,
                (true, sv::ir::FfEdge::Neg) => DomainKind::ClockNegedge,
                (false, sv::ir::FfEdge::Pos) => DomainKind::ResetAsyncHigh,
                (false, sv::ir::FfEdge::Neg) => DomainKind::ResetAsyncLow,
            };
            ff_event_roles.push(FfEventRole {
                signal: event.signal().to_string(),
                kind,
                clock: clock.signal().to_string(),
                clock_kind: match clock.edge() {
                    sv::ir::FfEdge::Pos => DomainKind::ClockPosedge,
                    sv::ir::FfEdge::Neg => DomainKind::ClockNegedge,
                },
            });
        }
    }
    let drivers = ModuleDrivers::new(module, &constants, &parameter_types);
    let shared_memories = shared_edge_memories(module, &drivers, foreign_writes, warnings);
    let shared_variables = shared_edge_variables(module, &drivers);
    let shared_all = shared_memories
        .union(&shared_variables)
        .chain(shared_process_variables.into_iter().flatten())
        .cloned()
        .collect();
    validate_variable_driver_ranges(module, &drivers, &shared_all)?;
    warn_initial_always_ff_writes(module, &drivers, warnings);
    validate_foreign_drivers(module, &drivers, &shared_memories, foreign_writes)?;
    // Track creation order before scheduling can reorder process indices.
    let required = required_level_processes(module, &drivers);
    // The drivers above were scanned before the scheduled edges move, as
    // the roles were: the rare rewrite works on a copy.
    let scheduled = module
        .ff_processes()
        .iter()
        .any(|process| needs_host_request(module, process.body(), &mut HashSet::default()))
        .then(|| {
            module.clone().schedule_edge_processes(|process| {
                needs_host_request(module, process.body(), &mut HashSet::default())
            })
        });
    let module = scheduled.as_ref().unwrap_or(module);
    let scheduled_comb = module
        .comb_processes()
        .iter()
        .any(|process| {
            matches!(
                process.kind(),
                sv::ir::CombProcessKind::AlwaysComb
                    | sv::ir::CombProcessKind::AlwaysLatch
                    | sv::ir::CombProcessKind::AlwaysStar
            ) && needs_combinational_host_request(module, process.body(), &mut HashSet::default())
        })
        .then(|| {
            module
                .clone()
                .run_comb_and_latch_processes(|process| {
                    needs_combinational_host_request(
                        module,
                        process.body(),
                        &mut HashSet::default(),
                    )
                })
                .run_comb_processes_as_processes(!four_state, |_, process| {
                    needs_combinational_host_request(
                        module,
                        process.body(),
                        &mut HashSet::default(),
                    )
                })
        });
    let module = scheduled_comb.as_ref().unwrap_or(module);
    let name = module.name().to_string();
    let Declarations {
        package_variables,
        mut next_id,
        mut variables,
        mut name_to_id,
        port_order,
        mut initial_memory_values,
    } = if let Some(source) = shared.continuation {
        // Only the connection of a foreign hold differs. Its storage
        // remains a declaration of the forcing module in both programs.
        if let Some(functions) = calls
            .as_deref_mut()
            .and_then(|graph| graph.out_of_line.as_mut())
        {
            functions.retained.clone_from(&source.retained);
            functions.framed.clone_from(&source.framed);
        }
        let mut declarations = source.declarations.clone();
        for var in declarations.variables.values_mut() {
            if var
                .force_control
                .is_some_and(|slot| slot.foreign && matches!(slot.role, ForceSlotRole::Hold))
            {
                var.force_control = None;
            }
        }
        declarations
    } else {
        declare_variables(
            module,
            &constants,
            &parameter_types,
            reflected_paths,
            DeclarationMode::Scheduled,
            warnings,
        )?
    };

    let forceable = variables
        .iter()
        .filter_map(|(&id, var)| {
            if var.kind == VariableKind::Parameter {
                return None;
            }
            let name = &var.path[0];
            force_signals.iter().any(|path| name == path).then_some(id)
        })
        .collect::<Vec<_>>();
    for id in forceable {
        let target = variables[&id].clone();
        if variables.values().any(|variable| {
            variable
                .force_control
                .is_some_and(|slot| slot.procedural && slot.target == id)
        }) {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "host force of `{}`, which a procedural force also forces",
                target.path[0]
            )));
        }
        // Whole packed variables only. Array elements require a separately
        // specified addressing contract rather than a guessed flat offset.
        if !target.array_dims.is_empty() || target.embedded_strings.is_some() {
            continue;
        }
        for (prefix, width, is_4state) in [
            (FORCE_ENABLE, 1, false),
            (FORCE_VALUE, target.width, target.is_4state),
        ] {
            let control_name = format!("{prefix}{}", target.path[0]);
            if name_to_id.contains_key(&control_name) {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "signal `{control_name}` conflicts with a compiler force control"
                )));
            }
            let mut control = target.clone();
            control.force_control = Some(ForceSlot {
                target: id,
                role: if prefix == FORCE_ENABLE {
                    ForceSlotRole::Enable
                } else {
                    ForceSlotRole::Value
                },
                procedural: false,
                foreign: false,
                stored: false,
            });
            control.path = vec![control_name.clone()];
            control.width = width;
            control.signed = false;
            control.is_4state = is_4state;
            control.kind = VariableKind::Variable;
            control.hidden = true;
            control.packed_ranges = vec![(width as i128 - 1, 0)];
            control.type_kind = if is_4state {
                PortTypeKind::Logic
            } else {
                PortTypeKind::Bit
            };
            let control_id = next_var_id(&mut next_id);
            variables.insert(control_id, control);
            name_to_id.insert(control_name, control_id);
        }
    }

    if shared.continuation.is_none() {
        procedural::register_locals(
            module,
            &mut variables,
            &mut name_to_id,
            &mut next_id,
            &constants,
            &parameter_types,
        )?;
    }
    // A state module names the package variables of the root's function
    // sites by its own variables of them (see `out_of_line::Home`).
    if let Some(link) = calls
        .as_deref_mut()
        .and_then(|graph| graph.out_of_line.as_mut())
        .and_then(|functions| functions.home.as_mut())
    {
        link.aliases = package_variables
            .iter()
            .map(|(id, package, variable)| ((package.clone(), variable.clone()), *id))
            .collect();
    }
    // A combinational definition can replace a level-sensitive process
    // when the authored events cover the inputs that determine its result.
    let level_sensitive = match level_lists {
        LevelLists::Processes => None,
        LevelLists::Lowered { demoted } => Some(demoted),
    }
    .filter(|_| {
        module
            .initial_processes()
            .iter()
            .any(|process| process.level_sensitive().is_some())
    })
    .map(|demoted| {
        let pm = procedural::ProcModule::new(
            module,
            &tables,
            &mut variables,
            &mut name_to_id,
            &constants,
            &parameter_types,
            four_state,
            warnings,
        );
        module.clone().lower_level_sensitive_processes(|process| {
            !demoted.contains(&process.creation_order())
                && !required.contains(&process.creation_order())
                && process
                    .level_sensitive()
                    .is_some_and(|(items, body)| pm.can_lower_level_list(items, body))
        })
    });
    let module = level_sensitive.as_ref().unwrap_or(module);
    let mut repeated_ff_writes = Vec::new();
    let mut edge_streams = Vec::new();
    let (
        (
            event_bodies,
            split_commit_ff_blocks,
            reset_clock_map,
            parallel_ff_parts,
            event_vars,
            delayed_sites,
            next_state_forms,
            arena,
            edge_schedule,
            staged_nba_bindings,
            alias_working_bindings,
        ),
        mut runtime_event_sites,
        mut runtime_errors,
        mut extern_functions,
        ff_initial_strings,
    ) = {
        let mut pm = procedural::ProcModule::new(
            module,
            &tables,
            &mut variables,
            &mut name_to_id,
            &constants,
            &parameter_types,
            four_state,
            warnings,
        );
        pm.calls = calls.as_deref_mut();
        let foreign = pm
            .out_of_line()
            .map(|functions| std::mem::take(&mut functions.foreign))
            .unwrap_or_default();
        strength_format::register(&mut pm, module, &drivers, foreign_writes)?;
        pm.mark_recursive(module);
        pm.observe_storage(module, &foreign);
        let blocks = lower_ff_processes(
            module,
            &mut pm,
            ff_parts,
            &drivers,
            next_state,
            &ff_event_roles,
            &shared_memories,
            foreign_writes,
            &shared_variables,
            same_instance_aliased,
            same_instance_alias_groups,
            &mut repeated_ff_writes,
            shared.continuation.is_some().then_some(&mut edge_streams),
        )?;
        (
            blocks,
            std::mem::take(&mut pm.runtime.event_sites),
            std::mem::take(&mut pm.runtime.errors),
            std::mem::take(&mut pm.externs.functions),
            std::mem::take(&mut pm.initial_strings),
        )
    };
    initial_memory_values.extend(ff_initial_strings);
    mark_ff_event_domains(&event_vars, &mut variables);
    let (
        initial_values,
        declaration_values,
        folded_initial_memory_values,
        mut processes,
        mut kernels,
        wait_sites,
        mut nba_sites,
        nba_switches,
        host_request_sites,
        event_assignments,
        unit_sites,
    ) = lower_initial_processes(
        module,
        &tables,
        &mut variables,
        &mut name_to_id,
        &constants,
        &parameter_types,
        four_state,
        &mut runtime_event_sites,
        &mut runtime_errors,
        &mut extern_functions,
        warnings,
        calls,
        shared.continuation.is_some(),
    )?;
    // The delayed flip-flop updates are published by their domains' commit
    // units through timed nonblocking sites; one synthetic process groups
    // the module's sites for publication. Its kernel never runs.
    if !delayed_sites.is_empty() {
        let index = processes.len();
        let publication = delayed_publication_process(&mut variables, index);
        if shared.continuation.is_some() {
            kernels.push(staging::KernelOrigin {
                wait_base: 0,
                streams: staging::Streams::default(),
                resume: publication.slots.resume,
                process: None,
                captures: Vec::new(),
                suspensions: Vec::new(),
            });
        }
        processes.push(publication);
        nba_sites.extend(delayed_sites.into_iter().map(|mut site| {
            site.process = index;
            site
        }));
    }
    let mut declaration_initial_memory_values = initial_memory_values.clone();
    declaration_initial_memory_values.extend(declaration_values);
    initial_memory_values.extend(initial_values);

    // Lower the synthesized edge writers as ordinary process targets.
    // Their storage is internal once those writes have been recorded.
    for binding in clocked {
        binding.bind(&mut variables, &name_to_id)?;
    }
    let shared_variables = variables
        .iter()
        .map(|(&id, variable)| (id, variable.to_symbolic_variable()))
        .collect();
    let instances = lower_instances(module, &constants, &parameter_types, defparams)?;

    Ok(LoweredSvModule {
        kernels,
        edge_streams,
        edge_schedule,
        source: std::sync::Arc::new(module.clone()),
        implicit_nets_allowed,
        sim_module: SimModule {
            testbench_variables: Default::default(),
            time_precision: None,
            time_scale: celox_design::TimeScale::default(),
            name,
            variables: shared_variables,
            ff_access_summaries: HashMap::default(),
            event_bodies,
            split_commit_ff_blocks,
            parallel_ff_parts,
            instances: HashMap::default(),
            instance_ports: Default::default(),
            indexed_instance_names: HashSet::default(),
            instance_index_bases: HashMap::default(),
            comb_blocks: Vec::new(),
            comb_observers: Vec::<CombObserver<SourceVarId>>::new(),
            runtime_errors,
            runtime_event_sites,
            memory_file_bases: Vec::new(),
            extern_functions,
            initial_memory_values,
            declaration_initial_memory_values,
            folded_initial_memory_values,
            comb_boundaries: HashMap::default(),
            arena,
            reset_clock_map,
            event_sensed_signals: Vec::new(),
            processes,
            functions: Vec::new(),
            function_frames: Vec::new(),
            imported_functions: Vec::new(),
            package_bindings: HashMap::default(),
            hierarchical_bindings: HashMap::default(),
            ref_port_bindings: Vec::new(),
            staged_nba_bindings,
            alias_working_bindings,
            counter_slots: Vec::new(),
            pending_slots: Vec::new(),
            comb_alternatives: Vec::new(),
            wait_sites,
            nba_sites,
            nba_switches,
            host_request_sites,
            time_slot: name_to_id.get(TIME_SLOT).copied(),
            sample_shadows: Vec::new(),
            initial_copies: Vec::new(),
            next_state: next_state_forms,
        },
        variables,
        port_order,
        signal_names: name_to_id,
        constants: constants.clone(),
        parameter_types,
        instances,
        package_variables,
        event_copies: event_vars.copies,
        event_assignments,
        repeated_ff_writes,
        inout_driven_inside: HashSet::default(),
        interconnect_names: interconnect_names(module),
        interconnect_resolutions: HashMap::default(),
        interconnect_element_resolutions: HashMap::default(),
        calls: None,
        unit_sites,
    })
}

fn mark_ff_event_domains(
    event_vars: &FfEventVars,
    variables: &mut HashMap<SourceVarId, SvVariable>,
) {
    for (id, kind) in event_vars.kinds() {
        if let Some(variable) = variables.get_mut(&id) {
            variable.domain_kind = kind;
            variable.type_kind = match kind {
                DomainKind::ResetAsyncHigh => PortTypeKind::ResetAsyncHigh,
                DomainKind::ResetAsyncLow => PortTypeKind::ResetAsyncLow,
                _ => PortTypeKind::Clock,
            };
        }
    }
}

/// The widths and signedness of the parameters a module can name.
pub(super) fn module_parameter_types(module: &sv::ir::Module) -> HashMap<String, (usize, bool)> {
    module
        .imported_parameters()
        .iter()
        .chain(module.parameters())
        .filter_map(|parameter| {
            Some((
                parameter.name().to_string(),
                (
                    parameter.resolved_width()?,
                    parameter.resolved_signed().unwrap_or(false),
                ),
            ))
        })
        .collect()
}

pub(super) fn module_constants_with_overrides(
    module: &sv::ir::Module,
    parameter_overrides: &[LoweredSvParameterOverride],
) -> HashMap<String, i128> {
    let override_values: HashMap<&str, &sv::ir::ConstExpr> = parameter_overrides
        .iter()
        .filter_map(|parameter| {
            parameter
                .value
                .as_ref()
                .map(|value| (parameter.name.as_str(), value))
        })
        .collect();
    let mut constants = HashMap::default();
    // The package parameters a module uses come before its own.
    for parameter in module.imported_parameters() {
        if let Some(value) = parameter.resolved_value() {
            constants.insert(parameter.name().to_string(), value);
        }
    }
    for parameter in module.parameters() {
        let value = if let Some(override_value) = override_values.get(parameter.name()) {
            sv::typecheck::eval_const_expr(override_value, &constants)
        } else {
            parameter.resolved_value().or_else(|| {
                parameter
                    .value()
                    .and_then(|expr| sv::typecheck::eval_const_expr(expr, &constants))
            })
        };
        if let Some(value) = value {
            constants.insert(parameter.name().to_string(), value);
        }
    }

    constants
}

pub(super) fn interconnect_names(module: &sv::ir::Module) -> HashSet<String> {
    module
        .ports()
        .iter()
        .filter(|port| port.is_interconnect())
        .map(|port| port.name().to_string())
        .chain(
            module
                .signals()
                .iter()
                .filter(|signal| signal.is_interconnect())
                .map(|signal| signal.name().to_string()),
        )
        .collect()
}
