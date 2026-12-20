//! A wire crossing a port can have drivers on both sides (23.3.3.1,
//! 23.3.3.7). Send each subtree's contributions out through the port,
//! then distribute the resolved range back to every reader. Reading
//! the visible port as a drive would feed the bus back into itself.
use super::*;

type Net = (ModuleId, SourceVarId);
type Path = LogicPath<SourceVarId>;

#[derive(Clone, Copy)]
struct Wire {
    signal: SourceVarId,
    width: usize,
    visible: SourceVarId,
    drive: SourceVarId,
    resolution: sv::ast::NetResolution,
}

fn unsupported(detail: impl Into<String>) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "shared wire port",
        detail.into(),
        None,
    )
}

pub(in crate::lowering) fn resolve(
    root: ModuleId,
    modules: &mut HashMap<ModuleId, SimModule>,
    lowered: &HashMap<ModuleId, LoweredSvModule>,
    four_state: bool,
    shared: &HashMap<Net, sv::ast::NetResolution>,
) -> Result<(), ParserError> {
    if shared.is_empty() {
        return Ok(());
    }
    let mut wires = HashMap::<ModuleId, Vec<Wire>>::default();
    let mut next = HashMap::default();
    let mut nets: Vec<_> = shared.keys().copied().collect();
    nets.sort_unstable_by_key(|(m, v)| (m.0, v.0));
    for (owner, signal) in nets {
        let info = &lowered[&owner];
        let var = &info.variables[&signal];
        let name = &var.path[0];
        let visible = info.signal_names[&sample(name)];
        let drive = if owner != root && var.kind.is_port() {
            let module = modules.get_mut(&owner).unwrap();
            let n = next
                .entry(owner)
                .or_insert_with(|| module.variables.keys().map(|v| v.0).max().unwrap_or(0) + 1);
            let id = SourceVarId(*n);
            *n += 1;
            let mut private = module.variables[&visible].clone();
            private.path = vec![format!("@drive:{name}")];
            module.variables.insert(id, private);
            id
        } else {
            visible
        };
        wires.entry(owner).or_default().push(Wire {
            signal,
            width: var.width,
            visible,
            drive,
            resolution: shared[&(owner, signal)],
        });
    }

    for (&owner, module) in modules.iter_mut() {
        let own = wires.get(&owner).map_or(&[][..], Vec::as_slice);
        let mut connected = HashSet::default();
        if !own.is_empty() {
            let mut drivers: HashMap<_, _> = own.iter().map(|w| (w.visible, Vec::new())).collect();
            let mut keep = Vec::new();
            for mut block in std::mem::take(&mut module.comb_blocks) {
                let Some(&target) = block.target.var() else {
                    keep.push(block);
                    continue;
                };
                if shared.contains_key(&(owner, target.id)) {
                    // The corresponding strength path retains the full
                    // driver. Decode the logic once, after resolution.
                    continue;
                }
                let Some(parts) = drivers.get_mut(&target.id) else {
                    keep.push(block);
                    continue;
                };
                if !net_resolution::joinable(&block) {
                    return Err(unsupported("non-continuous driver"));
                }
                // A collapsed connection is an exact copy of a range of
                // strength bytes. Reverse it for readback and take only
                // the child's private drive as a contribution.
                if block.transparent_copy
                    && let SLTNode::Input {
                        variable, access, ..
                    } = *module.arena.get(block.expr)
                    && let Some(port) = module.instance_ports.get(variable)
                {
                    let (name, index, sample) = (port.name.clone(), port.index, port.variable);
                    let child = module.instances[&name][index - module.instance_index(&name, 0)];
                    let Some(wire) = wires
                        .get(&child)
                        .and_then(|list| list.iter().find(|w| w.visible == sample))
                    else {
                        return Err(unsupported("missing net on connected output"));
                    };
                    connected.insert((name.clone(), index, sample));
                    let out = module.instance_ports.bind(&name, index, wire.drive);
                    let src = VarAtomBase::new(out, access.lsb, access.msb);
                    block = path(
                        target,
                        read(&mut module.arena, src)?,
                        [src].into_iter().collect(),
                        true,
                    );
                    copy(
                        &mut module.arena,
                        &mut keep,
                        variable,
                        access.lsb / 8,
                        target.id,
                        target.access.lsb / 8,
                        (access.msb + 1 - access.lsb) / 8,
                    )?;
                }
                parts.push(block);
            }
            module.comb_blocks = keep;
            for &wire in own {
                let controls = force_controls(&lowered[&owner], wire.signal);
                join(module, wire, &drivers[&wire.visible], four_state, controls)?;
            }
        }
        // Different instances of the same specialization can be wired
        // differently. An unconnected or unshared port sees its own drive.
        for (name, children) in &module.instances {
            for (pos, child) in children.iter().enumerate() {
                let Some(ports) = wires.get(child) else {
                    continue;
                };
                let index = module.instance_index(name, pos);
                for wire in ports {
                    if wire.drive == wire.visible
                        || connected.contains(&(name.clone(), index, wire.visible))
                    {
                        continue;
                    }
                    let visible = module.instance_ports.bind(name, index, wire.visible);
                    let drive = module.instance_ports.bind(name, index, wire.drive);
                    copy(
                        &mut module.arena,
                        &mut module.comb_blocks,
                        visible,
                        0,
                        drive,
                        0,
                        wire.width,
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Split only at driver boundaries. A partial connection contributes
/// nothing outside its selected bits.
fn join(
    module: &mut SimModule,
    wire: Wire,
    drivers: &[Path],
    four_state: bool,
    controls: Option<(SourceVarId, SourceVarId)>,
) -> Result<(), ParserError> {
    let arena = &mut module.arena;
    let access = |p: &Path| p.target.var().unwrap().access;
    let mut cuts = vec![0, wire.width];
    for part in drivers {
        let a = access(part);
        cuts.extend([a.lsb / 8, (a.msb + 1) / 8]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    for pair in cuts.windows(2) {
        let (low, end) = (pair[0], pair[1]);
        let width = end - low;
        let mut sources = HashSet::default();
        let mut values = Vec::new();
        for part in drivers {
            let a = access(part);
            if a.lsb <= low * 8 && a.msb >= end * 8 - 1 {
                sources.extend(part.sources.iter().copied());
                values.push((part.expr, low - a.lsb / 8));
            }
        }
        let range = net_strength::combine_ranges(arena, &values, width, wire.resolution)
            .map_err(|e| unsupported(e.to_string()))?;
        let packed = |id| VarAtomBase::new(id, low * 8, end * 8 - 1);
        let mut drive = path(packed(wire.drive), range, sources, false);
        // Apply the override once to the whole resolved net. The ordinary
        // drivers remain live underneath it, including on release.
        if let Some(controls) = controls {
            apply_force(arena, &mut drive, controls, four_state)?;
        }
        module.comb_blocks.push(drive);
        let src = packed(wire.visible);
        let node = read(arena, src)?;
        let (value, _) = net_strength::resolve(
            arena,
            &[node],
            &[net_strength::Drive::Passed { node, offset: 0 }],
            width,
            four_state,
            false,
            wire.resolution,
        )
        .map_err(|e| unsupported(e.to_string()))?;
        module.comb_blocks.push(path(
            VarAtomBase::new(wire.signal, low, end - 1),
            value,
            [src].into_iter().collect(),
            false,
        ));
    }
    Ok(())
}
