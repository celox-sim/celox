//! A wire crossing a port can have drivers on both sides (23.3.3.1,
//! 23.3.3.7). Send each subtree's contributions out through the port,
//! then distribute the resolved range back to every reader. Reading
//! the visible port as a drive would feed the bus back into itself.
use super::*;

type Net = (ModuleId, SourceVarId);
type Path = LogicPath<SourceVarId>;
type Terminal = (SourceVarId, usize);
pub(in crate::lowering) type Switches = HashMap<ModuleId, Vec<[Terminal; 2]>>;

/// Bind the passive inout terminals of each instance to actual net bits
/// before driver resolution, including part selects and concatenations.
pub(in crate::lowering) fn switches(
    ids: &HashMap<LoweredSvModuleKey, ModuleId>,
    modules: &HashMap<ModuleId, LoweredSvModule>,
    allow_shared: bool,
) -> Result<Switches, sv::AnalyzerError> {
    let mut links = Switches::default();
    for (&owner, module) in modules {
        for instance in &module.instances {
            let Some(child) = ids
                .get(&LoweredSvModuleKey::instance_key(instance))
                .and_then(|id| modules.get(id))
            else {
                continue;
            };
            if !child
                .source
                .ports()
                .iter()
                .any(|p| !p.tran_links().is_empty())
            {
                continue;
            }
            let authored = expand_structure_connections(
                &instance.port_connections,
                &module.source,
                &child.source,
                None,
            )
            .map_err(|error| procedural::unsupported(error.to_string()))?;
            let elements;
            let connections = if let Some((position, count)) = instance.array_element {
                elements = array_element_connections(
                    &authored,
                    None,
                    (&module.source, &child.source),
                    (&child.signal_names, &child.variables),
                    position,
                    count,
                    &module.variables,
                    &module.signal_names,
                    &module.constants,
                    &module.parameter_types,
                )
                .map_err(|error| procedural::unsupported(error.to_string()))?;
                elements.as_slice()
            } else {
                authored.as_ref()
            };
            let terminal = |formal: &str, mut bit: usize| -> Option<Terminal> {
                let port = connections.iter().find(|c| c.formal == formal)?;
                let parts = input_parts(
                    port.actual_expr.as_ref()?,
                    &module.variables,
                    &module.signal_names,
                    &module.constants,
                    &module.parameter_types,
                )?;
                for part in parts.into_iter().rev() {
                    let width = part.access.msb - part.access.lsb + 1;
                    if bit < width {
                        let var = &module.variables[&part.signal];
                        let wire = module
                            .source
                            .signals()
                            .iter()
                            .find(|s| s.name() == var.path[0])?;
                        return (allow_shared
                            && !var.kind.is_port()
                            && wire.is_net()
                            && wire.net_resolution() == sv::ast::NetResolution::Wire
                            && force_controls(module, part.signal).is_none())
                        .then_some((part.signal, part.access.lsb + bit));
                    }
                    bit -= width;
                }
                None
            };
            for port in child.source.ports() {
                for link in port.tran_links() {
                    let Some((a, b)) = terminal(port.name(), link.bit)
                        .zip(terminal(&link.other_port, link.other_bit))
                    else {
                        return Err(procedural::unsupported(
                            "bidirectional switch requires local wire or tri actuals",
                        ));
                    };
                    if a != b {
                        links.entry(owner).or_default().push([a, b]);
                    }
                }
            }
        }
    }
    Ok(links)
}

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
    switches: &Switches,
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
        let mut connected = HashMap::default();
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
                    // Concatenated actuals cover consecutive low bits.
                    // A narrower actual leaves the upper bits private.
                    let end = connected.entry((name.clone(), index, sample)).or_insert(0);
                    *end = (*end).max((access.msb + 1) / 8);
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
            if let Some(links) = switches.get(&owner) {
                pass_switches(module, own, links, &mut drivers)?;
            }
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
                    let offset = connected
                        .get(&(name.clone(), index, wire.visible))
                        .copied()
                        .unwrap_or(0);
                    if wire.drive == wire.visible || offset == wire.width {
                        continue;
                    }
                    let visible = module.instance_ports.bind(name, index, wire.visible);
                    let drive = module.instance_ports.bind(name, index, wire.drive);
                    copy(
                        &mut module.arena,
                        &mut module.comb_blocks,
                        visible,
                        offset,
                        drive,
                        offset,
                        wire.width - offset,
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Resolve at each terminal before passing its contribution across a
/// nonresistive switch (28.13). A supply can suppress an incoming strong
/// drive even though both would be strong on the next wire.
fn pass_switches(
    module: &mut SimModule,
    wires: &[Wire],
    links: &[[Terminal; 2]],
    drivers: &mut HashMap<SourceVarId, Vec<Path>>,
) -> Result<(), ParserError> {
    let visible: HashMap<_, _> = wires.iter().map(|w| (w.signal, w.visible)).collect();
    // Give each local drive its own byte before it fans out through
    // attenuation and resolution. Keeping these expressions nested
    // makes constant evaluation revisit the same subtrees exponentially.
    let arena = &mut module.arena;
    let mut next = module.variables.keys().map(|v| v.0).max().unwrap_or(0) + 1;
    let mut capture = |template, value, sources| {
        let id = SourceVarId(next);
        next += 1;
        let mut byte = module.variables[&template].clone();
        byte.path = vec![format!("@tran:{}", id.0)];
        byte.packed_ranges = vec![(7, 0)];
        byte.packed_dims = vec![8];
        byte.metadata.width = 8;
        byte.module_affiliated = false;
        module.variables.insert(id, byte);
        let target = VarAtomBase::new(id, 0, 7);
        module.comb_blocks.push(path(target, value, sources, false));
        target
    };
    let mut graph = HashMap::<Terminal, Vec<Terminal>>::default();
    for &[a, b] in links {
        graph.entry(a).or_default().push(b);
        graph.entry(b).or_default().push(a);
    }
    let mut seen = HashSet::default();
    let mut edges = HashSet::default();
    for &[root, _] in links {
        if !seen.insert(root) {
            continue;
        }
        let mut pending = vec![root];
        let mut terminals = Vec::new();
        let mut tree = Vec::new();
        let mut chords = Vec::new();
        let mut values = HashMap::default();
        while let Some(node @ (signal, bit)) = pending.pop() {
            let id = visible[&signal];
            terminals.push(node);
            let mut local = Vec::new();
            let mut inputs = HashSet::default();
            for part in &drivers[&id] {
                let a = part.target.var().unwrap().access;
                if a.lsb <= bit * 8 && a.msb >= bit * 8 + 7 {
                    local.push((part.expr, bit - a.lsb / 8));
                    inputs.extend(part.sources.iter().copied());
                }
            }
            if !local.is_empty() {
                let drive =
                    net_strength::combine_ranges(arena, &local, 1, sv::ast::NetResolution::Wire)
                        .map_err(|e| unsupported(e.to_string()))?;
                values.insert(node, capture(id, drive, inputs));
            }
            for &next in &graph[&node] {
                if edges.contains(&(next, node)) || !edges.insert((node, next)) {
                    continue;
                }
                if seen.insert(next) {
                    pending.push(next);
                    tree.push((node, next));
                } else if node != next {
                    chords.push((node, next));
                }
            }
        }
        if values.is_empty() {
            continue;
        }
        // On a tree, an inward sweep followed by an outward sweep
        // covers every simple path. A value reflected back to a wire
        // adds no new drive: resolution is idempotent and a second
        // nonresistive switch never reduces strength any further.
        let mut send = |from: Terminal, to: Terminal| -> Result<(), ParserError> {
            let Some(&source) = values.get(&from) else {
                return Ok(());
            };
            let drive = read(arena, source)?;
            let mut range = net_strength::channel(arena, drive, None, false)
                .map_err(|e| unsupported(e.to_string()))?;
            let mut sources = HashSet::from_iter([source]);
            if let Some(&current) = values.get(&to) {
                sources.insert(current);
                let local = read(arena, current)?;
                range = net_strength::channel(arena, local, Some(range), false)
                    .map_err(|e| unsupported(e.to_string()))?;
            }
            values.insert(to, capture(visible[&to.0], range, sources));
            Ok(())
        };
        // Every extra edge can extend a path by one more tree segment.
        // Unroll only the distinct chords, never the set of simple paths.
        let rounds = chords.len().min(terminals.len() - 1);
        for round in 0..=rounds {
            for &(a, b) in tree.iter().rev() {
                send(b, a)?;
            }
            for &(a, b) in &tree {
                send(a, b)?;
            }
            if round < rounds {
                for &(a, b) in &chords {
                    send(a, b)?;
                    send(b, a)?;
                }
            }
        }
        for terminal @ (signal, bit) in terminals {
            let id = visible[&signal];
            let source = values[&terminal];
            let range = read(arena, source)?;
            drivers.get_mut(&id).unwrap().push(path(
                VarAtomBase::new(id, bit * 8, bit * 8 + 7),
                range,
                [source].into_iter().collect(),
                false,
            ));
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
