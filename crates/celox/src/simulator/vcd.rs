//! Pure, host-runtime-free VCD signal descriptor building and IEEE 1800-2023
//! 21.7.1 `$dumpvars` target resolution, shared by both `Simulator` and
//! `TimedInterpExecutor`.

use celox_design::{HostRequestSite, HostRequestValue, RuntimeSchema};
use celox_runtime::VcdSignalDesc;
use num_bigint::BigUint;
use num_traits::ToPrimitive;

use crate::backend::SimBackend;
use crate::ir::{AbsoluteAddr, RuntimeDesign, RuntimeInstance, SignalSlot};

/// Bit width for VCD recording, `Some(0)` for a scalar `string` variable in the
/// backend heap, or `None` for non-dumpable types (arrays of strings, objects).
pub(crate) fn waveform_width(
    design: &RuntimeDesign,
    address: &AbsoluteAddr,
    width: usize,
) -> Option<usize> {
    let Some(metadata) = design.state_objects.get(address) else {
        return Some(width);
    };
    match metadata.value_kind {
        celox_design::ValueKind::Bits => Some(width),
        celox_design::ValueKind::StrRef if metadata.array_dims.is_empty() => Some(0),
        _ => None,
    }
}

/// Whether `address` is an unpacked array whose total element count exceeds
/// `trace_max_array`. Scalar and packed variables always return `false`.
pub(crate) fn exceeds_trace_max_array(
    design: &RuntimeDesign,
    address: &AbsoluteAddr,
    trace_max_array: Option<usize>,
) -> bool {
    let Some(limit) = trace_max_array else {
        return false;
    };
    let Some(metadata) = design.state_objects.get(address) else {
        return false;
    };
    if metadata.array_dims.is_empty() {
        return false;
    }
    let elements = metadata
        .array_dims
        .iter()
        .copied()
        .fold(1usize, usize::saturating_mul);
    elements > limit
}

/// Build hierarchical VCD signal descriptors for every dumpable variable in
/// `design` in deterministic instance/declaration order, using real module
/// hierarchy scope names (`Top`, `Top.dut`, package names).
///
/// Variables backed by strided unpacked arrays are skipped because `VcdWriter`
/// reads contiguous packed storage.
pub(crate) fn build_design_vcd_descs<B: SimBackend>(
    design: &RuntimeDesign,
    backend: &B,
    four_state: bool,
    trace_max_array: Option<usize>,
) -> Vec<VcdSignalDesc> {
    let top_name = design
        .instances()
        .find(|instance| instance.path.0.is_empty())
        .map(|instance| instance.module_name.clone())
        .unwrap_or_else(|| "top".into());
    let hidden_root = design.hidden_root;

    let mut sorted_instances: Vec<_> = design.instances().collect();
    sorted_instances.sort_by_key(|instance| instance.id);

    let mut descs = Vec::new();
    for instance in sorted_instances {
        let package = design.is_package_instance(instance.id);
        let path = instance.display_path.join(".");
        if hidden_root && !package && path.is_empty() {
            continue;
        }
        let scope = if package || hidden_root {
            path
        } else if path.is_empty() {
            top_name.clone()
        } else {
            format!("{top_name}.{path}")
        };
        for (var_path, address) in instance.ordered_paths() {
            let signal = backend.resolve_signal(address);
            let Some(width) = waveform_width(design, address, signal.width) else {
                continue;
            };
            if exceeds_trace_max_array(design, address, trace_max_array) {
                continue;
            }
            if signal
                .array_layout
                .is_some_and(|array| array.element_stride * 8 != array.element_width)
            {
                continue;
            }
            let name = var_path.join(".");
            descs.push(VcdSignalDesc {
                scope: scope.clone(),
                name,
                offset: signal.offset,
                width,
                is_4state: four_state && signal.is_4state,
            });
        }
    }
    descs
}

pub(crate) fn request_owner<'a, A>(
    design: &'a RuntimeDesign,
    schema: &RuntimeSchema<AbsoluteAddr>,
    site: &HostRequestSite<A>,
) -> Option<&'a RuntimeInstance> {
    // Direct processes share storage on the root. Their lexical instance
    // (including any indices) is carried by the relocated request.
    if let Some(celox_design::FormatScope::Absolute(scope)) = &site.scope {
        let root = design.root_instance()?;
        if *scope == root.module_name {
            return Some(root);
        }
        let path = scope.strip_prefix(&root.module_name)?.strip_prefix('.')?;
        return design
            .instances()
            .find(|i| i.display_path.join(".") == path);
    }
    let slots = schema.processes.get(site.process.index())?;
    design
        .instances()
        .find(|i| i.state_addresses().contains(&slots.resume))
}

pub(crate) fn request_filename<B: SimBackend>(
    backend: &B,
    arg: &HostRequestValue<SignalSlot>,
    value: &BigUint,
) -> Result<String, String> {
    let bytes = if arg.value_kind == celox_design::ValueKind::StrRef {
        backend
            .heap()
            .string(value.to_u32().ok_or("invalid string handle")?)
            .to_vec()
    } else {
        value
            .to_bytes_be()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect()
    };
    if bytes.contains(&0) {
        return Err("filename contains a NUL byte".into());
    }
    String::from_utf8(bytes).map_err(|_| "filename is not UTF-8".into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DumpComponent {
    pub(crate) name: String,
    pub(crate) indices: Vec<i128>,
}

impl DumpComponent {
    pub(crate) fn name(name: String) -> Self {
        Self {
            name,
            indices: Vec::new(),
        }
    }
}

pub(crate) struct DumpTarget {
    pub(crate) package: bool,
    pub(crate) components: Vec<DumpComponent>,
}

// Generated hierarchy names may combine scopes (g[0].u). Escaped authored
// names remain one component, including any punctuation in their spelling.
pub(crate) fn generated_dump_components(text: &str) -> Vec<DumpComponent> {
    let mut components = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if rest.starts_with('\\') {
            components.push(DumpComponent::name(rest.to_string()));
            break;
        }
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        if end == 0 {
            return vec![DumpComponent::name(text.to_string())];
        }
        let mut component = DumpComponent::name(rest[..end].to_string());
        rest = &rest[end..];
        while let Some(indexed) = rest.strip_prefix('[') {
            let Some(end) = indexed.find(']') else {
                return vec![DumpComponent::name(text.to_string())];
            };
            let Ok(index) = indexed[..end].parse::<i128>() else {
                return vec![DumpComponent::name(text.to_string())];
            };
            component.indices.push(index);
            rest = &indexed[end + 1..];
        }
        components.push(component);
        if let Some(next) = rest.strip_prefix('.') {
            rest = next;
        } else if !rest.is_empty() {
            return vec![DumpComponent::name(text.to_string())];
        }
    }
    components
}

pub(crate) fn instance_dump_components(
    instance: &RuntimeInstance,
    top: &DumpComponent,
) -> Vec<DumpComponent> {
    let mut components = vec![top.clone()];
    for ((name, _), display) in instance.path.0.iter().zip(&instance.display_path) {
        let mut part = generated_dump_components(name);
        // The authored name and its indexed display name are separate in
        // metadata, so an escaped literal bracket cannot become an index.
        if let Some(suffix) = display
            .strip_prefix(name)
            .filter(|suffix| !suffix.is_empty())
        {
            let indexed = generated_dump_components(&format!("instance{suffix}"));
            if let (Some(last), Some(indices)) = (part.last_mut(), indexed.first()) {
                last.indices.extend_from_slice(&indices.indices);
            }
        }
        components.extend(part);
    }
    components
}

/// The target of a `$dumpvars` argument `text` in the scope `owner`, below
/// the root `top`; `tops` are the top-level modules a hidden root of several
/// holds, which absolute names and names that start at a top begin with.
pub(crate) fn decode_dump_target(
    text: &str,
    top: &DumpComponent,
    tops: &[DumpComponent],
    owner: &[DumpComponent],
) -> Result<DumpTarget, String> {
    let mut fields = text.split('\0');
    let (kind, mut components) = if fields.next() == Some("celox.dump.path.v1") {
        let kind = fields.next().ok_or("invalid $dumpvars path metadata")?;
        let mut components: Vec<DumpComponent> = Vec::new();
        while let Some(tag) = fields.next() {
            let value = fields.next().ok_or("invalid $dumpvars path metadata")?;
            match tag {
                "name" => components.push(DumpComponent::name(value.to_string())),
                "index" => components
                    .last_mut()
                    .ok_or("invalid $dumpvars index metadata")?
                    .indices
                    .push(
                        value
                            .parse()
                            .map_err(|_| "invalid $dumpvars index metadata")?,
                    ),
                _ => return Err("invalid $dumpvars path metadata".into()),
            }
        }
        (kind, components)
    } else {
        // Existing plain site metadata remains readable by this runtime.
        if let Some(absolute) = text.strip_prefix("$root.") {
            ("absolute", generated_dump_components(absolute))
        } else if let Some((package, variable)) = text.split_once("::") {
            let mut components = vec![DumpComponent::name(package.to_string())];
            components.extend(generated_dump_components(variable));
            ("package", components)
        } else {
            ("relative", generated_dump_components(text))
        }
    };
    if !matches!(kind, "relative" | "local" | "absolute" | "package") {
        return Err("invalid $dumpvars path kind metadata".into());
    }
    if components.is_empty() {
        return Err("$dumpvars selection is empty".into());
    }
    if !tops.is_empty()
        && (kind == "absolute"
            || kind == "relative" && components.first().is_some_and(|first| tops.contains(first)))
    {
        components.insert(0, top.clone());
    } else if kind == "local" || (kind == "relative" && components.first() != Some(top)) {
        let mut qualified = owner.to_vec();
        qualified.extend(components);
        components = qualified;
    }
    Ok(DumpTarget {
        package: kind == "package",
        components,
    })
}

pub(crate) fn dump_target_matches(
    scope: &[DumpComponent],
    variable: &[DumpComponent],
    package: bool,
    targets: &[DumpTarget],
    levels: usize,
) -> bool {
    let full = scope.iter().chain(variable).cloned().collect::<Vec<_>>();
    targets.iter().any(|target| {
        if target.package != package {
            return false;
        }
        if full == target.components {
            return true;
        }
        if package {
            return false;
        }
        if scope.starts_with(&target.components) {
            return levels == 0 || scope.len() - target.components.len() < levels;
        }
        // A named generate scope may own variables without a child module.
        let variable_scope = &full[..full.len().saturating_sub(1)];
        target.components.len() > scope.len()
            && variable_scope.starts_with(&target.components)
            && (levels == 0 || variable_scope.len() - target.components.len() < levels)
    })
}

/// Result of resolving a `$dumpvars` call's scope/variable selection against
/// the design's internal state.
pub(crate) struct DumpvarsSelection {
    pub(crate) descs: Vec<VcdSignalDesc>,
    #[cfg(feature = "host-runtime")]
    pub(crate) targets: Vec<DumpTarget>,
    #[cfg(feature = "host-runtime")]
    pub(crate) levels: usize,
    #[cfg(feature = "host-runtime")]
    pub(crate) top_name: String,
    #[cfg(feature = "host-runtime")]
    pub(crate) hidden_root: bool,
    pub(crate) names_instances: bool,
    pub(crate) excluded_by_max_array: bool,
}

/// Resolve the internal design signals selected by a `$dumpvars` call.
pub(crate) fn select_dumpvars_descs<B: SimBackend>(
    design: &RuntimeDesign,
    schema: &RuntimeSchema<AbsoluteAddr>,
    backend: &B,
    site: &HostRequestSite<SignalSlot>,
    args: &[BigUint],
    trace_max_array: Option<usize>,
) -> Result<DumpvarsSelection, String> {
    let levels = args
        .first()
        .map(|value| {
            value
                .to_usize()
                .ok_or("$dumpvars levels exceeds host range".to_string())
        })
        .transpose()?
        .unwrap_or(0);
    let owner =
        request_owner(design, schema, site).ok_or("$dumpvars process has no owning instance")?;

    let top_name = design
        .instances()
        .find(|instance| instance.path.0.is_empty())
        .map(|instance| instance.module_name.clone())
        .unwrap_or_else(|| "top".into());
    // The root of several top-level modules is no scope: each top
    // is a scope of its own (IEEE 1800-2023 23.3.1).
    let hidden_root = design.hidden_root;
    let tops: Vec<_> = if hidden_root {
        design
            .instances()
            .filter(|instance| instance.path.0.len() == 1)
            .map(|instance| DumpComponent::name(instance.path.0[0].0.clone()))
            .collect()
    } else {
        Vec::new()
    };
    let top = DumpComponent::name(top_name.clone());
    let owner_components = instance_dump_components(owner, &top);
    let targets = if site.strings.is_empty() {
        vec![DumpTarget {
            package: false,
            components: if args.is_empty() {
                vec![top.clone()]
            } else {
                owner_components.clone()
            },
        }]
    } else {
        site.strings
            .iter()
            .map(|name| decode_dump_target(name, &top, &tops, &owner_components))
            .collect::<Result<Vec<_>, _>>()?
    };

    let mut sorted_instances: Vec<_> = design.instances().collect();
    sorted_instances.sort_by_key(|instance| instance.id);

    let mut descs = Vec::new();
    let mut excluded_by_max_array = false;
    for instance in &sorted_instances {
        let package = design.is_package_instance(instance.id);
        let path = instance.display_path.join(".");
        if hidden_root && !package && path.is_empty() {
            continue;
        }
        let scope = if package || hidden_root {
            path.clone()
        } else if path.is_empty() {
            top_name.clone()
        } else {
            format!("{top_name}.{path}")
        };
        let scope_components = if package {
            vec![DumpComponent::name(
                path.strip_suffix("::").unwrap_or(&path).to_string(),
            )]
        } else {
            instance_dump_components(instance, &top)
        };
        for (path, address) in instance.ordered_paths() {
            let name = path.join(".");
            let variable_components = path
                .iter()
                .flat_map(|part| generated_dump_components(part))
                .collect::<Vec<_>>();
            let selected = if package && args.is_empty() && site.strings.is_empty() {
                true
            } else {
                dump_target_matches(
                    &scope_components,
                    &variable_components,
                    package,
                    &targets,
                    levels,
                )
            };
            if !selected {
                continue;
            }
            let signal = backend.resolve_signal(address);
            let Some(width) = waveform_width(design, address, signal.width) else {
                continue;
            };
            if exceeds_trace_max_array(design, address, trace_max_array) {
                excluded_by_max_array = true;
                continue;
            }
            if signal
                .array_layout
                .is_some_and(|array| array.element_stride * 8 != array.element_width)
            {
                return Err("$dumpvars requires packed array storage".into());
            }
            descs.push(VcdSignalDesc {
                scope: scope.clone(),
                name,
                offset: signal.offset,
                width,
                is_4state: backend.layout().four_state && signal.is_4state,
            });
        }
    }

    // A module instance whose levels hold no variable selects nothing, which
    // is no error (IEEE 1800-2023 21.7.1.2); a name of nothing dumpable is.
    let names_instances = targets.iter().all(|target| {
        !target.package
            && sorted_instances.iter().any(|instance| {
                !design.is_package_instance(instance.id)
                    && instance_dump_components(instance, &top) == target.components
            })
    });

    Ok(DumpvarsSelection {
        descs,
        #[cfg(feature = "host-runtime")]
        targets,
        #[cfg(feature = "host-runtime")]
        levels,
        #[cfg(feature = "host-runtime")]
        top_name,
        #[cfg(feature = "host-runtime")]
        hidden_root,
        names_instances,
        excluded_by_max_array,
    })
}
