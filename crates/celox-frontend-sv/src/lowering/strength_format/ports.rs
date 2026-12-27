//! Propagate strength across collapsed net ports (IEEE 1800-2023 23.3.3).
//! Strength is separate from the logic value. An assignment in the
//! receiving scope starts a new drive and ends this traversal.
use super::*;

pub(in crate::lowering) mod shared;

pub(super) fn net_names(module: &sv::ir::Module) -> HashSet<&str> {
    module
        .ports()
        .iter()
        .filter(|p| p.is_net())
        .map(|p| p.name())
        .chain(
            module
                .signals()
                .iter()
                .filter(|s| s.is_net())
                .map(|s| s.name()),
        )
        .collect()
}

/// A static connection can select or rearrange net bits. Use the same
/// packed offsets as an output lvalue, but exclude casts and conversions
/// that would start a new drive on an input.
pub(in crate::lowering) fn input_parts(
    expr: &Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
    constants: &HashMap<String, i128>,
    parameter_types: &HashMap<String, (usize, bool)>,
) -> Option<Vec<OutputLvalueAccess>> {
    fn direct(expr: &Expr) -> bool {
        match expr {
            Expr::Ident(_) => true,
            Expr::Select { expr, .. } => direct(expr),
            Expr::Concat(parts) => parts.iter().all(direct),
            _ => false,
        }
    }
    if !direct(expr) {
        return None;
    }
    output_lvalue_accesses(expr, variables, names, constants, parameter_types)
}

/// Allocate the same unsigned two-state sample as `register` for a net
/// discovered after procedural lowering. Each bit holds a byte of strength.
fn register_sample(
    owner: ModuleId,
    module: &mut LoweredSvModule,
    name: &str,
    next_ids: &mut HashMap<ModuleId, SourceVarId>,
) -> Result<Option<SourceVarId>, sv::AnalyzerError> {
    let hidden = sample(name);
    if module.signal_names.contains_key(&hidden) {
        return Ok(None);
    }
    let Some(signal) = module.signal_names.get(name) else {
        return Ok(None);
    };
    let width = module.variables[signal]
        .width
        .checked_mul(8)
        .ok_or_else(|| {
            procedural::unsupported("net strength storage exceeds addressable memory")
        })?;
    let variable = SvVariable {
        float: None,
        value_kind: celox_design::ValueKind::Bits,
        path: vec![hidden.clone()],
        width,
        signed: false,
        is_4state: false,
        is_unpacked_struct: false,
        embedded_strings: None,
        union_default: None,
        packed_ranges: vec![(width as i128 - 1, 0)],
        array_dims: Vec::new(),
        unpacked_ranges: Vec::new(),
        domain_kind: DomainKind::Other,
        kind: VariableKind::Variable,
        type_kind: PortTypeKind::Bit,
        source: None,
        hidden: false,
        force_control: None,
        sampled_from: None,
        history_of: None,
        activation_scratch: false,
    };
    let next = next_ids.entry(owner).or_insert_with(|| {
        SourceVarId(module.variables.keys().map(|v| v.0).max().unwrap_or(0) + 1)
    });
    let id = next_var_id(next);
    module
        .sim_module
        .variables
        .insert(id, variable.to_symbolic_variable());
    module.variables.insert(id, variable);
    module.signal_names.insert(hidden, id);
    Ok(Some(id))
}

/// All specializations are known here, before their continuous drivers
/// are lowered. Shared nets need strength for resolution even without `%v`.
pub(in crate::lowering) fn propagate<'a>(
    ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &mut HashMap<ModuleId, LoweredSvModule>,
    references: impl Iterator<Item = (&'a ModuleId, &'a Vec<hierarchy::HierarchicalReference>)>,
    shared: &HashMap<(ModuleId, SourceVarId), sv::ast::NetResolution>,
) -> Result<(), sv::AnalyzerError> {
    let mut next_ids = HashMap::default();
    let mut shared: Vec<_> = shared.keys().copied().collect();
    shared.sort_unstable_by_key(|(owner, id)| (owner.0, id.0));
    for (owner, id) in shared {
        let module = modules.get_mut(&owner).unwrap();
        let name = module.variables[&id].path[0].clone();
        register_sample(owner, module, &name, &mut next_ids)?;
    }
    let mut pending = Vec::new();
    for (&owner, module) in modules.iter() {
        for (name, &id) in module.signal_names.iter() {
            if let Some(name) = name.strip_prefix(PREFIX) {
                pending.push((owner, name.to_string(), id));
            }
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    let nets: HashMap<_, _> = modules
        .iter()
        .map(|(&owner, m)| (owner, net_names(&m.source)))
        .collect();
    let mut sources = HashMap::<_, Vec<_>>::default();
    // A hierarchical read denotes the target object itself, which
    // can in turn be driven through a collapsed port (23.6).
    for (&owner, aliases) in references {
        for alias in aliases {
            if !alias.signal.local && alias.signal.is_net {
                // An assignment through this name may contribute a
                // locally resolved range to the target's final sample.
                for target in &alias.targets {
                    sources
                        .entry(target.clone())
                        .or_default()
                        .push((owner, alias.signal.name.clone()));
                }
                sources
                    .entry((owner, alias.signal.name.clone()))
                    .or_default()
                    .extend(alias.targets.iter().cloned());
            }
        }
    }
    for (&owner, parent) in modules.iter() {
        for instance in &parent.instances {
            let Some(&child_id) = ids.get(&LoweredSvModuleKey::instance_key(instance)) else {
                continue;
            };
            let child = &modules[&child_id];
            for port in &instance.port_connections {
                let Some(expr) = &port.actual_expr else {
                    continue;
                };
                let Some(&formal) = child.signal_names.get(&port.formal) else {
                    continue;
                };
                if !nets[&child_id].contains(port.formal.as_str()) {
                    continue;
                }
                let Some(direction) = child_port_direction(child, &child.variables[&formal]) else {
                    continue;
                };
                let mut actuals = HashSet::default();
                if direction == VariableKind::Input {
                    let Some(parts) = input_parts(
                        expr,
                        &parent.variables,
                        &parent.signal_names,
                        &parent.constants,
                        &parent.parameter_types,
                    ) else {
                        continue;
                    };
                    for part in parts {
                        actuals.insert(parent.variables[&part.signal].path[0].clone());
                    }
                } else {
                    procedural::expr_idents(expr, &mut actuals);
                }
                for actual in actuals {
                    if !nets[&owner].contains(actual.as_str()) {
                        continue;
                    }
                    let outer = (owner, actual);
                    let inner = (child_id, port.formal.clone());
                    let (to, from) = match direction {
                        VariableKind::Output => (outer, inner),
                        VariableKind::Input => (inner, outer),
                        _ => continue,
                    };
                    sources.entry(to).or_default().push(from);
                }
            }
        }
    }
    drop(nets);
    pending.sort_unstable_by_key(|(owner, _, id)| (owner.0, id.0));
    while let Some((owner, name, _)) = pending.pop() {
        let Some(upstream) = sources.remove(&(owner, name)) else {
            continue;
        };
        for (source, name) in upstream {
            let module = modules.get_mut(&source).unwrap();
            if let Some(id) = register_sample(source, module, &name, &mut next_ids)? {
                pending.push((source, name, id));
            }
        }
    }
    Ok(())
}

fn path(
    target: VarAtomBase<SourceVarId>,
    expr: NodeId,
    sources: HashSet<VarAtomBase<SourceVarId>>,
    transparent_copy: bool,
) -> LogicPath<SourceVarId> {
    LogicPath {
        target: LogicPathTarget::Var(target),
        expr,
        sources,
        transparent_copy,
        address_sources: HashSet::default(),
        previous_sources: HashSet::default(),
        local_inputs: Vec::new(),
        order_before: HashSet::default(),
        comb_capture_enable_sites: Vec::new(),
        comb_capture_enable_always: false,
        pre_lower_nodes: Vec::new(),
    }
}

fn read(
    arena: &mut SLTNodeArena<SourceVarId>,
    v: VarAtomBase<SourceVarId>,
) -> Result<NodeId, ParserError> {
    Ok(arena.alloc(SLTNode::Input {
        variable: v.id,
        access: v.access,
        index: Vec::new(),
        signed: false,
    })?)
}

pub(in crate::lowering) fn copy(
    arena: &mut SLTNodeArena<SourceVarId>,
    paths: &mut Vec<LogicPath<SourceVarId>>,
    target: SourceVarId,
    to: usize,
    source: SourceVarId,
    from: usize,
    width: usize,
) -> Result<(), ParserError> {
    let range = |id, bit: usize| VarAtomBase::new(id, bit * 8, (bit + width) * 8 - 1);
    let src = range(source, from);
    paths.push(path(
        range(target, to),
        read(arena, src)?,
        [src].into_iter().collect(),
        true,
    ));
    Ok(())
}

fn strength_error(error: sv::AnalyzerError) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "net strength",
        error.to_string(),
        None,
    )
}

/// A wider inout has no incoming drive above the connected low bits.
/// Keep HiZ even if the logic representation has already lost Z.
pub(in crate::lowering) fn floating(
    arena: &mut SLTNodeArena<SourceVarId>,
    paths: &mut Vec<LogicPath<SourceVarId>>,
    target: SourceVarId,
    offset: usize,
    width: usize,
) -> Result<(), ParserError> {
    let range = net_strength::combine_ranges(arena, &[], width, sv::ast::NetResolution::Wire)
        .map_err(strength_error)?;
    paths.push(path(
        VarAtomBase::new(target, offset * 8, (offset + width) * 8 - 1),
        range,
        HashSet::default(),
        false,
    ));
    Ok(())
}

fn strong(
    arena: &mut SLTNodeArena<SourceVarId>,
    node: NodeId,
    width: usize,
    four_state: bool,
) -> Result<NodeId, ParserError> {
    net_strength::resolve(
        arena,
        &[node],
        &[net_strength::Drive::Fixed(sv::ir::DriveStrength::STRONG)],
        width,
        four_state,
        true,
        sv::ast::NetResolution::Wire,
    )
    .map(|(_, v)| v.expect("observed strength"))
    .map_err(strength_error)
}

/// A variable output contributes a packed value across the port boundary
/// (23.3.3.2). Only a net port participates in collapsed-net readback.
pub(in crate::lowering) fn variable_output(child: &LoweredSvModule, id: SourceVarId) -> bool {
    let var = &child.variables[&id];
    var.kind == VariableKind::Output
        && matches!(
            array_assignment_value(var),
            Some(sv::ir::ArrayAssignmentValue::Packed(_))
        )
        && child
            .source
            .ports()
            .iter()
            .any(|port| !port.is_net() && child.signal_names.get(port.name()) == Some(&id))
}

/// Preserve the implicit port assignment as its own driver. Sampling
/// the receiving wire instead would feed back the resolved value.
pub(in crate::lowering) fn drive_output(
    arena: &mut SLTNodeArena<SourceVarId>,
    paths: &mut Vec<LogicPath<SourceVarId>>,
    sample: SourceVarId,
    four_state: bool,
) -> Result<(), ParserError> {
    let value = paths.last().expect("output port assignment");
    let BitAccess { lsb, msb } = value.target.var().expect("output lvalue").access;
    let expr = strong(arena, value.expr, msb - lsb + 1, four_state)?;
    paths.push(path(
        VarAtomBase::new(sample, lsb * 8, (msb + 1) * 8 - 1),
        expr,
        value.sources.clone(),
        false,
    ));
    Ok(())
}

pub(in crate::lowering) fn input(
    arena: &mut SLTNodeArena<SourceVarId>,
    paths: &mut Vec<LogicPath<SourceVarId>>,
    target: SourceVarId,
    parts: &[OutputLvalueAccess],
    strength: impl Fn(SourceVarId) -> Option<SourceVarId>,
    width: usize,
    inout: bool,
    four_state: bool,
) -> Result<(), ParserError> {
    let ordinary = paths.len() - 1;
    let default_drive = |arena: &mut SLTNodeArena<SourceVarId>,
                         paths: &mut Vec<LogicPath<SourceVarId>>,
                         offset: usize,
                         size: usize|
     -> Result<(), ParserError> {
        let value = &paths[ordinary];
        let node = if size == width {
            value.expr
        } else {
            arena.alloc(SLTNode::Slice {
                expr: value.expr,
                access: BitAccess::new(offset, offset + size - 1),
            })?
        };
        let expr = strong(arena, node, size, four_state)?;
        paths.push(path(
            VarAtomBase::new(target, offset * 8, (offset + size) * 8 - 1),
            expr,
            value.sources.clone(),
            false,
        ));
        Ok(())
    };
    let size = |part: &OutputLvalueAccess| part.access.msb - part.access.lsb + 1;
    if !inout
        && parts
            .iter()
            .try_fold(0usize, |n, part| n.checked_add(size(part)))
            != Some(width)
    {
        return default_drive(arena, paths, 0, width);
    }
    // The rightmost concatenation member drives the low bits. Variable
    // members have no net strength and get their own default drive.
    let mut offset = 0;
    for part in parts.iter().rev() {
        if offset == width {
            break;
        }
        let size = size(part).min(width - offset);
        if let Some(source) = strength(part.signal) {
            copy(arena, paths, target, offset, source, part.access.lsb, size)?;
        } else {
            default_drive(arena, paths, offset, size)?;
        }
        offset += size;
    }
    if offset < width {
        floating(arena, paths, target, offset, width - offset)?;
    }
    Ok(())
}

fn force_controls(info: &LoweredSvModule, id: SourceVarId) -> Option<(SourceVarId, SourceVarId)> {
    let name = &info.variables[&id].path[0];
    let control = |role| {
        info.signal_names
            .get(&sv::ir::force_control_name(&role, name))
            .copied()
    };
    Some((
        control(sv::ir::ForceRole::Enable)?,
        control(sv::ir::ForceRole::Value)?,
    ))
}

/// A force overrides all drivers (10.6.2). A forced bit takes the
/// default strength of its replacement, independently of the strength
/// of any masked driver. Each bit of the enable selects a whole byte.
pub(in crate::lowering) fn apply_force(
    arena: &mut SLTNodeArena<SourceVarId>,
    block: &mut LogicPath<SourceVarId>,
    (enabled, forced): (SourceVarId, SourceVarId),
    four_state: bool,
) -> Result<(), ParserError> {
    let access = block.target.var().expect("net strength").access;
    let (lo, hi) = (access.lsb / 8, access.msb / 8);
    let width = hi - lo + 1;
    let value = VarAtomBase::new(forced, lo, hi);
    let node = read(arena, value)?;
    let replacement = strong(arena, node, width, four_state)?;
    let mut mask = Vec::with_capacity(width * 8);
    for bit in (lo..=hi).rev() {
        let select = read(arena, VarAtomBase::new(enabled, bit, bit))?;
        mask.extend([(select, 1); 8]);
    }
    let mask = arena.alloc(SLTNode::Concat(mask))?;
    block.expr = masked::select_masked(arena, mask, replacement, block.expr, width * 8, false)?;
    block
        .sources
        .extend([VarAtomBase::new(enabled, lo, hi), value]);
    block.transparent_copy = false;
    Ok(())
}

/// Unconnected nets and variable/expression drivers have no incoming
/// range. Derive the default strong drive (or HiZ) from the actual value.
pub(in crate::lowering) fn complete(
    root: ModuleId,
    modules: &mut HashMap<ModuleId, SimModule>,
    lowered: &HashMap<ModuleId, LoweredSvModule>,
    four_state: bool,
    shared: &HashMap<(ModuleId, SourceVarId), sv::ast::NetResolution>,
) -> Result<(), ParserError> {
    for (owner, module) in modules.iter_mut() {
        let info = &lowered[owner];
        let mut remaining: HashMap<_, _> = info
            .signal_names
            .iter()
            .filter_map(|(name, &target)| {
                let name = name.strip_prefix(PREFIX)?;
                if module.hierarchical_bindings.contains_key(&target) {
                    return None;
                }
                let id = info.signal_names[name];
                let var = &info.variables[&id];
                (*owner == root || child_port_direction(info, var) != Some(VariableKind::Input))
                    .then_some((target, (id, var.width, Vec::new())))
            })
            .collect();
        if remaining.is_empty() {
            continue;
        }
        // Switch terminals and delayed net bits retain the range next
        // to the decoded logic bit. Use it instead of reconstructing a
        // strong drive from the logic value.
        let mut terminals = HashMap::default();
        for (key, &src) in info.signal_names.iter() {
            if let Some((name, index)) = terminal(key)
                && let Some(&target) = info.signal_names.get(&sample(name))
                && let Some((id, _, _)) = remaining.get(&target)
                && let Some(bit) = packed_index_offset(&info.variables[id], index)
            {
                terminals.insert((target, bit), src);
            }
        }
        for block in &mut module.comb_blocks {
            if let Some(&target) = block.target.var()
                && let Some((_, _, ranges)) = remaining.get_mut(&target.id)
            {
                let bit = target.access.lsb / 8;
                ranges.push((bit, target.access.msb / 8 + 1));
                if let Some(source) = terminals.remove(&(target.id, bit)) {
                    debug_assert_eq!(target.access.msb, bit * 8 + 7);
                    let src = VarAtomBase::new(source, 0, 7);
                    *block = path(
                        target,
                        read(&mut module.arena, src)?,
                        [src].into_iter().collect(),
                        true,
                    );
                }
            }
        }
        let mut terminals: Vec<_> = terminals.into_iter().collect();
        terminals.sort_unstable_by_key(|((id, bit), _)| (id.0, *bit));
        for ((target, bit), src) in terminals {
            copy(
                &mut module.arena,
                &mut module.comb_blocks,
                target,
                bit,
                src,
                0,
                1,
            )?;
            remaining.get_mut(&target).unwrap().2.push((bit, bit + 1));
        }
        let mut forces = HashMap::default();
        let mut remaining: Vec<_> = remaining.into_iter().collect();
        remaining.sort_unstable_by_key(|(target, _)| target.0);
        for (target, (id, width, mut ranges)) in remaining {
            // Shared wires get HiZ for missing drives when the contributions
            // from all connected ports are joined. Reading their visible
            // value here would feed the resolved bus back into itself.
            if shared.contains_key(&(*owner, id)) {
                continue;
            }
            if let Some(controls) = force_controls(info, id) {
                forces.insert(target, controls);
            }
            ranges.sort_unstable();
            let mut start = 0;
            for (end, after) in ranges.into_iter().chain([(width, width)]) {
                if start < end {
                    let src = VarAtomBase::new(id, start, end - 1);
                    let expr = read(&mut module.arena, src)?;
                    let expr = strong(&mut module.arena, expr, end - start, four_state)?;
                    module.comb_blocks.push(path(
                        VarAtomBase::new(target, 8 * start, 8 * end - 1),
                        expr,
                        [src].into_iter().collect(),
                        false,
                    ));
                }
                start = start.max(after);
            }
        }
        if !forces.is_empty() {
            for block in &mut module.comb_blocks {
                if let Some(&controls) = block.target.var().and_then(|t| forces.get(&t.id)) {
                    apply_force(&mut module.arena, block, controls, four_state)?;
                }
            }
        }
    }
    Ok(())
}
