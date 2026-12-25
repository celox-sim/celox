use crate::{HashMap, HashSet};

use celox_testbench::{
    CompiledExpr, ComponentLibrary, ComponentParameterValue, ExecutableTestbench,
    TestbenchComponent, TestbenchTarget, TestbenchValue,
};
use veryl_metadata::component_manifest::{ConnectionFacts, ConnectionTarget, ConnectionViolation};

mod host;
mod injected;
mod loader;
#[cfg(all(feature = "wasm-component", not(target_family = "wasm")))]
mod wasm;

use host::{ExternalInstance, HostContext, HostValue, PortDir, PortRole};
use loader::lookup_component_backend;

pub use injected::{
    InjectedCall, InjectedComponentHandler, InjectedComponents, InjectedHook, InjectedNamedValue,
    InjectedPort, InjectedResult, InjectedValue,
};

use crate::testbench::eval_backend_expr;
use crate::{EventHandle, SignalSlot, SimBackend};

/// Registers an in-process Veryl component implementation.
///
/// Dynamic and Wasm component libraries are discovered from their configured
/// paths; this entry point is intended for builtin components and tests.
pub fn register_static_component(
    name: &str,
    vtable: &'static veryl_component_sys::VrlComponentVTable,
) {
    loader::register_static_component(name, vtable);
}

/// Registers the manifest paired with an in-process component implementation.
pub fn register_static_component_manifest(name: &str, json: &str) {
    loader::register_static_manifest(name, json);
}

struct LiveInput {
    port: u32,
    expr: CompiledExpr,
    mask_source: Option<TestbenchTarget<SignalSlot, CompiledExpr>>,
    // Direct input bindings permit a chain of bitwise complements. Preserve
    // the source payload under X/Z at the component ABI, even though HDL
    // evaluation may canonicalize those unobservable payload bits.
    invert_unknown_payload: bool,
    width: usize,
}

struct LiveOutput {
    port: u32,
    name: String,
    target: TestbenchTarget<SignalSlot, CompiledExpr>,
    rtl_driven: bool,
}

struct LiveEvent {
    event_id: usize,
    port: u32,
    reset: bool,
}

struct LiveComponent {
    name: String,
    instance: ExternalInstance,
    host: HostContext,
    inputs: Vec<LiveInput>,
    outputs: Vec<LiveOutput>,
    events: Vec<LiveEvent>,
    fire_count: u64,
}

#[derive(Default)]
pub(crate) struct ComponentRuntime {
    components: Vec<LiveComponent>,
    last_trace_values: Vec<(num_bigint::BigUint, num_bigint::BigUint)>,
    // (clock domain, reset event); None is the single-clock tick path, which
    // also routes reset callbacks through clocks derived from that tick.
    active_reset_events: Vec<(Option<usize>, usize)>,
    injected: InjectedComponents,
}

impl ComponentRuntime {
    pub(crate) fn set_injected(&mut self, injected: InjectedComponents) {
        self.injected = injected;
    }
}

pub(crate) struct ComponentWrite {
    pub(crate) target: TestbenchTarget<SignalSlot, CompiledExpr>,
    pub(crate) value: num_bigint::BigUint,
    pub(crate) mask_xz: num_bigint::BigUint,
    /// Bits written within the port. None means a whole-port write.
    write_mask: Option<num_bigint::BigUint>,
}

fn width_mask(width: usize) -> num_bigint::BigUint {
    if width == 0 {
        num_bigint::BigUint::default()
    } else {
        (num_bigint::BigUint::from(1u8) << width) - 1u8
    }
}

impl ComponentWrite {
    pub(crate) fn apply<B: SimBackend>(self, backend: &mut B) {
        let (value, mask_xz, written) = if let Some(selection) = &self.target.selection {
            let window = selection.window(
                &eval_backend_expr(backend, &selection.offset),
                self.target.signal.width,
            );
            if window.width == 0 {
                return;
            }
            let place = |bits| window.merge(num_bigint::BigUint::ZERO, bits);
            let written = self
                .write_mask
                .map_or_else(|| width_mask(window.width) << window.offset, place);
            (place(self.value), place(self.mask_xz), written)
        } else if let Some(written) = self.write_mask {
            (self.value, self.mask_xz, written)
        } else {
            backend.set_four_state(self.target.signal, self.value, self.mask_xz);
            return;
        };
        // The port buffer need not reflect assignments to the target between
        // callbacks. Preserve both planes of every bit this callback left alone.
        let merge = |old: num_bigint::BigUint, new: num_bigint::BigUint| {
            (&old ^ (&old & &written)) | (new & &written)
        };
        let (root, root_mask) = backend.get_four_state(self.target.signal);
        backend.set_four_state(
            self.target.signal,
            merge(root, value),
            merge(root_mask, mask_xz),
        );
    }
}

fn instance_seed(base: u64, test_name: &str, instance: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in base
        .to_le_bytes()
        .iter()
        .copied()
        .chain(test_name.bytes())
        .chain(instance.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[derive(Clone, Copy)]
struct ComponentOutputRange {
    start: usize,
    end: usize,
}

impl ComponentOutputRange {
    fn from_target(target: &TestbenchTarget<SignalSlot, CompiledExpr>) -> Option<Self> {
        let (start, width) = match &target.selection {
            Some(selection) => (
                usize::try_from(selection.offset.constant_u64()?).ok()?,
                selection.width,
            ),
            None => (0, target.signal.width),
        };
        let end = start.saturating_add(width).min(target.signal.width);
        Some(Self { start, end })
    }

    fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

struct ComponentOutputDriver {
    instance: String,
    range: Option<ComponentOutputRange>,
}

fn parameter_host_value(value: &ComponentParameterValue) -> HostValue {
    match value {
        ComponentParameterValue::Bits { words, width } => HostValue::Bits {
            words: words.clone(),
            width: *width,
        },
        ComponentParameterValue::String(value) => HostValue::Str(value.clone()),
    }
}

fn component_manifest(
    library: Option<&ComponentLibrary>,
    type_name: &str,
) -> Result<Option<veryl_metadata::ComponentManifest>, String> {
    if let Some(library) = library {
        let Some(json) = loader::library_manifest(&library.path) else {
            return Ok(None);
        };
        return loader::parse_library_manifest_json(&json, type_name);
    }
    loader::static_manifest(type_name)
        .map(|json| {
            veryl_metadata::ComponentManifest::parse(&json)
                .ok_or_else(|| format!("manifest of `{type_name}` cannot be parsed"))
        })
        .transpose()
}

fn validate_manifest(
    descriptor: &TestbenchComponent,
    type_name: &str,
    manifest: &veryl_metadata::ComponentManifest,
) -> Result<(), String> {
    let has_ports = !(manifest.ports.is_empty() && manifest.groups.is_empty());
    let mut bound = HashSet::default();
    for connection in &descriptor.connections {
        if !has_ports {
            break;
        }
        let Some(target) = manifest.connection_target(
            &connection.port,
            connection.group.as_deref(),
            connection.member.as_deref(),
        ) else {
            if connection.group.is_none() {
                return Err(format!(
                    "component `{}`: `{type_name}` declares no port named `{}`",
                    descriptor.instance, connection.port
                ));
            }
            continue;
        };
        let display = match &target {
            ConnectionTarget::Loose(port) => port.name.clone(),
            ConnectionTarget::Member(_, member) => connection
                .group
                .as_deref()
                .map(|group| format!("{group}.{}", member.member))
                .unwrap_or_else(|| connection.port.clone()),
        };
        if !bound.insert(display.clone()) {
            return Err(format!(
                "component `{}`: port `{display}` is connected more than once",
                descriptor.instance
            ));
        }
        let facts = ConnectionFacts {
            input: connection.input,
            drivable: connection.has_output,
            is_clock: connection.is_clock,
            is_reset: connection.is_reset,
        };
        if let Some(violation) = target.check(&facts).into_iter().next() {
            return Err(format!(
                "component `{}`: port `{display}` violates its manifest: {}",
                descriptor.instance,
                match violation {
                    ConnectionViolation::InvalidDirection(x) => format!("invalid direction `{x}`"),
                    ConnectionViolation::NotInput => "connection is not readable".into(),
                    ConnectionViolation::NotDrivable => "connection is not drivable".into(),
                    ConnectionViolation::NotClock | ConnectionViolation::ClockUndeclared => {
                        "connection is not a clock".into()
                    }
                    ConnectionViolation::NotReset | ConnectionViolation::ResetUndeclared => {
                        "connection is not a reset".into()
                    }
                }
            ));
        }
    }
    for (name, _) in &descriptor.params {
        if manifest.param(name).is_none() {
            return Err(format!(
                "component `{}`: `{type_name}` declares no parameter named `{name}`",
                descriptor.instance
            ));
        }
    }
    Ok(())
}

fn drain_logs(component: &mut LiveComponent) {
    use std::io::Write as _;

    let mut stderr = std::io::stderr().lock();
    for message in component.host.take_logs() {
        let _ = writeln!(stderr, "{message}");
    }
    let _ = stderr.flush();
}

fn words_to_biguint(words: &[u64]) -> num_bigint::BigUint {
    let bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    num_bigint::BigUint::from_bytes_le(&bytes)
}

fn take_output_writes(component: &mut LiveComponent) -> Vec<ComponentWrite> {
    let mut writes = Vec::new();
    for output in &component.outputs {
        if component.host.output_dirty_idx(output.port) {
            let (value, mask_xz) = component.host.output_planes(output.port);
            writes.push(ComponentWrite {
                target: output.target.clone(),
                value: words_to_biguint(value),
                mask_xz: words_to_biguint(mask_xz),
                write_mask: component.host.output_write_mask(output.port),
            });
        }
    }
    component.host.clear_output_dirty();
    writes
}

fn stage_component_inputs<B: SimBackend>(component: &mut LiveComponent, backend: &mut B) {
    for input in &component.inputs {
        let mut value = eval_backend_expr(backend, &input.expr).to_biguint();
        let mask_xz = if let Some(source) = &input.mask_source {
            let (mut raw, mut mask) = backend.get_four_state(source.signal);
            if let Some(selection) = &source.selection {
                let window = selection.window(
                    &eval_backend_expr(backend, &selection.offset),
                    source.signal.width,
                );
                let valid = width_mask(window.width);
                raw = ((raw >> window.offset) & &valid) << window.skip;
                mask = ((mask >> window.offset) & &valid) << window.skip;
                if backend.layout().four_state
                    && source.signal.is_4state
                    && selection.offset.bytecode().is_array_slice_window()
                {
                    let invalid = width_mask(selection.width) ^ (valid << window.skip);
                    raw |= &invalid;
                    mask |= invalid;
                }
            }
            if input.invert_unknown_payload {
                raw ^= &mask;
            }
            value = (value & (width_mask(input.width) ^ &mask)) | (raw & &mask);
            mask
        } else {
            num_bigint::BigUint::ZERO
        };
        let mut words: Vec<_> = value.iter_u64_digits().collect();
        let mut mask_words: Vec<_> = mask_xz.iter_u64_digits().collect();
        words.resize(input.width.div_ceil(64).max(1), 0);
        mask_words.resize(input.width.div_ceil(64).max(1), 0);
        component
            .host
            .set_input_masked(input.port, &words, &mask_words);
    }
}

// A clock supplied by a method becomes active only at the call. Check for
// such a binding before requiring a clock to be resolved during creation.
fn passes_clock<Event>(
    body: &[celox_testbench::ExecutableStatement<Event, SignalSlot>],
    name: &str,
) -> bool {
    use celox_testbench::TestbenchStatement as Statement;
    body.iter().any(|stmt| match stmt {
        Statement::ComponentMethod {
            instance,
            references,
            ..
        } => instance == name && references.iter().flat_map(|r| &r.members).any(|m| m.clock),
        Statement::If {
            then_block,
            else_block,
            ..
        } => passes_clock(then_block, name) || passes_clock(else_block, name),
        Statement::For { body, .. } => passes_clock(body, name),
        _ => false,
    })
}

impl ComponentRuntime {
    pub(crate) fn initialize<B: SimBackend>(
        &mut self,
        testbench: &ExecutableTestbench<B::Event, SignalSlot>,
        seed_base: u64,
        runtime_args: &[String],
        test_name: &str,
        use_4state: bool,
        simulator_backend: &mut B,
    ) -> Result<Vec<ComponentWrite>, String> {
        let descriptors = testbench.components();
        let bindings = testbench.component_bindings();
        let libraries = testbench.component_libraries();
        let file_base = testbench.component_file_base();
        self.components.clear();
        self.last_trace_values.clear();
        self.active_reset_events.clear();
        let mut initialized = Vec::with_capacity(descriptors.len());
        let mut initial_writes = Vec::new();
        let mut driven_outputs = HashMap::<SignalSlot, Vec<ComponentOutputDriver>>::default();
        let libraries: HashMap<_, _> = libraries
            .iter()
            .map(|library| (library.export.as_str(), library))
            .collect();

        for descriptor in descriptors {
            let binding = bindings
                .iter()
                .find(|binding| binding.instance == descriptor.instance)
                .ok_or_else(|| {
                    format!(
                        "component `{}` has no runtime connection binding",
                        descriptor.instance
                    )
                })?;
            if binding.connections.len() != descriptor.connections.len() {
                return Err(format!(
                    "component `{}` connection metadata does not match its runtime bindings",
                    descriptor.instance
                ));
            }
            let injected = self.injected.get(&descriptor.component).cloned();
            let library = libraries.get(descriptor.component.as_str()).copied();
            let type_name = library
                .map(|library| library.type_name.as_str())
                .unwrap_or(descriptor.component.as_str());
            let component_backend = if injected.is_none() {
                Some(
                    lookup_component_backend(
                        library.map(|library| library.path.as_path()),
                        type_name,
                    )
                    .map_err(|error| format!("component `{}`: {error}", descriptor.instance))?,
                )
            } else {
                None
            };
            let manifest = match &injected {
                Some(definition) => Some(definition.manifest.clone()),
                None => component_manifest(library, type_name)?,
            };
            if let Some(manifest) = &manifest {
                validate_manifest(descriptor, type_name, manifest)?;
            }
            let kind = injected
                .as_ref()
                .map(|definition| definition.kind)
                .unwrap_or_else(|| component_backend.as_ref().unwrap().kind());
            if descriptor.is_var_form && kind == veryl_component_sys::VRL_KIND_CLOCKED {
                return Err(format!(
                    "component `{}`: clocked component `{type_name}` must use inst form",
                    descriptor.instance
                ));
            }
            if !descriptor.is_var_form && kind == veryl_component_sys::VRL_KIND_METHOD_ONLY {
                return Err(format!(
                    "component `{}`: method-only component `{type_name}` must use var form",
                    descriptor.instance
                ));
            }

            let mut host = HostContext::new();
            host.runtime_args = runtime_args.to_owned();
            host.label = descriptor.instance.clone();
            host.use_4state = use_4state;
            host.seed = instance_seed(seed_base, test_name, &descriptor.instance);
            if let Some(base) = file_base {
                host.read_base = Some(base.to_path_buf());
                host.write_base = Some(
                    base.join("target")
                        .join("veryl-components")
                        .join("out")
                        .join(test_name),
                );
            }
            for (name, value) in &descriptor.params {
                host.add_param(name, parameter_host_value(value));
            }

            let mut inputs = Vec::new();
            let mut outputs = Vec::new();
            let mut events = Vec::new();
            let mut offered_ports = Vec::new();
            for (connection, binding) in descriptor.connections.iter().zip(&binding.connections) {
                if connection.port != binding.port {
                    return Err(format!(
                        "component `{}` connection `{}` is bound as `{}`",
                        descriptor.instance, connection.port, binding.port
                    ));
                }
                if connection.width == 0 {
                    return Err(format!(
                        "component `{}` port `{}` has undetermined width",
                        descriptor.instance, connection.port
                    ));
                }
                let input_port = if connection.input {
                    let role = if connection.is_clock {
                        PortRole::Clock
                    } else if connection.is_reset {
                        PortRole::Reset
                    } else {
                        PortRole::Data
                    };
                    let port = host.add_port_role(
                        &connection.port,
                        PortDir::Input,
                        role,
                        connection.width,
                    );
                    let expr = binding.input.as_ref().ok_or_else(|| {
                        format!(
                            "component `{}` input port `{}` has no source expression",
                            descriptor.instance, connection.port
                        )
                    })?;
                    inputs.push(LiveInput {
                        port,
                        expr: expr.clone(),
                        mask_source: binding.input_target.clone(),
                        invert_unknown_payload: expr
                            .bytecode()
                            .ops()
                            .iter()
                            .rev()
                            .take_while(|op| {
                                matches!(
                                    op,
                                    celox_testbench::ExprOpcode::Resize { .. }
                                        | celox_testbench::ExprOpcode::TypedUnary {
                                            op: celox_testbench::TestbenchOperator::BitNot,
                                            ..
                                        }
                                )
                            })
                            .filter(|op| {
                                matches!(
                                    op,
                                    celox_testbench::ExprOpcode::TypedUnary {
                                        op: celox_testbench::TestbenchOperator::BitNot,
                                        ..
                                    }
                                )
                            })
                            .count()
                            % 2
                            != 0,
                        width: connection.width as usize,
                    });
                    if connection.is_clock || connection.is_reset {
                        match binding.event {
                            Some(event) => events.push(LiveEvent {
                                event_id: event.id(),
                                port,
                                reset: connection.is_reset,
                            }),
                            None if connection.is_clock => {
                                return Err(format!(
                                    "component `{}` clock port `{}` has no runtime event source; connect it to a named clock signal",
                                    descriptor.instance, connection.port
                                ));
                            }
                            None => {
                                // Synchronous resets are ordinary staged inputs. They
                                // intentionally have no standalone runtime event and are
                                // observed by the component on its clock hook.
                            }
                        }
                    }
                    Some(port)
                } else {
                    None
                };
                let output_port = if connection.has_output {
                    let target = binding.output.clone().ok_or_else(|| {
                        format!(
                            "component `{}` output port `{}` has no destination",
                            descriptor.instance, connection.port
                        )
                    })?;
                    let port = host.add_port(&connection.port, PortDir::Output, connection.width);
                    outputs.push(LiveOutput {
                        port,
                        name: connection.port.clone(),
                        target,
                        rtl_driven: binding.output_rtl_driven,
                    });
                    Some(port)
                } else {
                    None
                };
                offered_ports.push((
                    connection.port.clone(),
                    connection.group.clone(),
                    input_port,
                    output_port,
                    connection.is_clock,
                    connection.is_reset,
                ));
            }

            if injected.is_some() {
                for (port_name, _, input, output, is_clock, is_reset) in &offered_ports {
                    if let Some(port) = input {
                        let direction = if *is_clock {
                            veryl_component_sys::VRL_DIR_CLOCK
                        } else if *is_reset {
                            veryl_component_sys::VRL_DIR_RESET
                        } else {
                            veryl_component_sys::VRL_DIR_INPUT
                        };
                        let resolved = host.svc_port_index(port_name, direction);
                        debug_assert_eq!(resolved, *port as i32);
                    }
                    if let Some(port) = output {
                        let resolved =
                            host.svc_port_index(port_name, veryl_component_sys::VRL_DIR_OUTPUT);
                        debug_assert_eq!(resolved, *port as i32);
                    }
                }
            }
            let instance = match injected {
                Some(definition) => ExternalInstance::create_injected(definition, &mut host),
                None => ExternalInstance::create(component_backend.unwrap(), &mut host),
            }
            .map_err(|error| format!("component `{}`: {error}", descriptor.instance))?;
            for (port_name, group, input, output, is_clock, is_reset) in &offered_ports {
                if group.is_none()
                    && !input.is_some_and(|port| host.port_touched(port))
                    && !output.is_some_and(|port| host.port_touched(port))
                {
                    return Err(format!(
                        "component `{}` did not resolve connected port `{port_name}`",
                        descriptor.instance
                    ));
                }
                if group.is_none()
                    && (*is_clock || *is_reset)
                    && let Some(port) = input
                {
                    let expected = if *is_clock {
                        PortRole::Clock
                    } else {
                        PortRole::Reset
                    };
                    if host.port_resolved_role(*port) != Some(expected) {
                        return Err(format!(
                            "component `{}` did not resolve `{port_name}` as a {} port",
                            descriptor.instance,
                            if *is_clock { "clock" } else { "reset" }
                        ));
                    }
                }
            }
            for group in offered_ports
                .iter()
                .filter_map(|(_, group, _, _, _, _)| group.as_deref())
            {
                let touched = offered_ports
                    .iter()
                    .any(|(_, candidate, input, output, _, _)| {
                        candidate.as_deref() == Some(group)
                            && (input.is_some_and(|port| host.port_touched(port))
                                || output.is_some_and(|port| host.port_touched(port)))
                    });
                if !touched {
                    return Err(format!(
                        "component `{}` did not resolve any member of connected interface `{group}`",
                        descriptor.instance
                    ));
                }
            }
            inputs.retain(|input| host.port_touched(input.port));
            outputs.retain(|output| host.port_touched(output.port));
            events.retain(|event| {
                host.port_resolved_role(event.port)
                    == Some(if event.reset {
                        PortRole::Reset
                    } else {
                        PortRole::Clock
                    })
            });
            for output in &outputs {
                if output.rtl_driven {
                    return Err(format!(
                        "component `{}` output `{}` conflicts with an RTL driver",
                        descriptor.instance, output.name
                    ));
                }
                let range = ComponentOutputRange::from_target(&output.target);
                let drivers = driven_outputs.entry(output.target.signal).or_default();
                if let Some(other) = drivers.iter().find(|other| {
                    range
                        .zip(other.range)
                        .is_none_or(|(range, other)| range.overlaps(other))
                }) {
                    return Err(format!(
                        "component `{}` output `{}` conflicts with component `{}`",
                        descriptor.instance, output.name, other.instance
                    ));
                }
                drivers.push(ComponentOutputDriver {
                    instance: descriptor.instance.clone(),
                    range,
                });
            }
            if kind == veryl_component_sys::VRL_KIND_CLOCKED
                && !events.iter().any(|event| !event.reset)
                && !passes_clock(testbench.statements(), &descriptor.instance)
            {
                return Err(format!(
                    "component `{}`: clocked component `{type_name}` resolved no clock port",
                    descriptor.instance
                ));
            }
            let mut component = LiveComponent {
                name: descriptor.instance.clone(),
                instance,
                host,
                inputs,
                outputs,
                events,
                fire_count: 0,
            };
            stage_component_inputs(&mut component, simulator_backend);
            let failures_before = component.host.failures().len();
            let rc = component.instance.on_init(&mut component.host);
            drain_logs(&mut component);
            let mut failures = component.host.take_failures();
            if rc != 0 && failures_before == 0 && failures.is_empty() {
                failures.push(format!(
                    "component `{}` hook `on_init` failed",
                    component.name
                ));
            }
            if !failures.is_empty() {
                return Err(failures.join("\n"));
            }
            initial_writes.extend(take_output_writes(&mut component));
            initialized.push(component);
        }
        self.components = initialized;
        Ok(initial_writes)
    }

    pub(crate) fn trace_descriptors(&self) -> Vec<celox_runtime::VcdExternalSignalDesc> {
        self.components
            .iter()
            .flat_map(|component| {
                component
                    .host
                    .trace_vars
                    .iter()
                    .map(|trace| celox_runtime::VcdExternalSignalDesc {
                        scope: component.name.clone(),
                        name: trace.name.clone(),
                        width: trace.width as usize,
                    })
            })
            .collect()
    }

    pub(crate) fn trace_values(&self) -> Vec<(num_bigint::BigUint, num_bigint::BigUint)> {
        if self.components.is_empty() {
            return self.last_trace_values.clone();
        }
        self.components
            .iter()
            .flat_map(|component| {
                component.host.trace_vars.iter().map(|trace| {
                    (
                        words_to_biguint(&trace.words),
                        num_bigint::BigUint::default(),
                    )
                })
            })
            .collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.components.is_empty()
    }

    pub(crate) fn has_scheduled_components(&self) -> bool {
        self.components
            .iter()
            .any(|component| !component.events.is_empty())
    }

    pub(crate) fn stage_inputs<B: SimBackend>(&mut self, event_id: usize, backend: &mut B) {
        for component in &mut self.components {
            if !component
                .events
                .iter()
                .any(|event| event.event_id == event_id)
            {
                continue;
            }
            stage_component_inputs(component, backend);
        }
    }

    pub(crate) fn fire(
        &mut self,
        event_id: usize,
        time: u64,
    ) -> Result<Vec<ComponentWrite>, String> {
        let active_reset_events = std::mem::take(&mut self.active_reset_events);
        let result = self.fire_matching(time, |component| {
            let triggered = component
                .events
                .iter()
                .find(|event| event.event_id == event_id)?;
            // A single-domain component's reset also covers a derived clock.
            // Multi-domain components require the wait's explicit clock match.
            let single_clock_domain = component
                .events
                .iter()
                .all(|event| event.reset || event.event_id == triggered.event_id);
            let reset = if triggered.reset {
                None
            } else {
                component.events.iter().find(|event| {
                    event.reset
                        && active_reset_events.iter().any(|&(clock, reset)| {
                            reset == event.event_id
                                && clock
                                    .is_none_or(|clock| clock == event_id || single_clock_domain)
                        })
                })
            };
            let event = reset.unwrap_or(triggered);
            Some((event.port, event.reset))
        });
        self.active_reset_events = active_reset_events;
        result
    }

    pub(crate) fn begin_reset_cycles(&mut self, reset_event_id: Option<usize>) {
        if let Some(id) = reset_event_id {
            self.active_reset_events.push((None, id));
        }
    }

    pub(crate) fn begin_reset_clock_cycles(
        &mut self,
        clock_event_id: usize,
        reset_event_id: Option<usize>,
    ) {
        if let Some(id) = reset_event_id {
            self.active_reset_events.push((Some(clock_event_id), id));
        }
    }

    pub(crate) fn end_reset_cycles(&mut self) {
        self.active_reset_events.clear();
    }

    fn fire_matching(
        &mut self,
        time: u64,
        select: impl Fn(&LiveComponent) -> Option<(u32, bool)>,
    ) -> Result<Vec<ComponentWrite>, String> {
        let mut writes = Vec::new();
        let mut failures = Vec::new();
        for component in &mut self.components {
            let Some((port, reset)) = select(component) else {
                continue;
            };
            component.host.time = time;
            component.host.fired_clock = port;
            let hook = if reset {
                "on_reset"
            } else {
                component.fire_count = component.fire_count.saturating_add(1);
                component.host.cycle = component.fire_count;
                "on_clock"
            };
            let failures_before = component.host.failures().len();
            let rc = if reset {
                component.instance.on_reset(&mut component.host)
            } else {
                component.instance.on_clock(&mut component.host)
            };
            if rc != 0 && component.host.failures().len() == failures_before {
                failures.push(format!(
                    "component `{}` hook `{hook}` failed",
                    component.name
                ));
            }
            drain_logs(component);
            failures.extend(component.host.take_failures());
            writes.extend(take_output_writes(component));
        }
        if failures.is_empty() {
            Ok(writes)
        } else {
            Err(failures.join("\n"))
        }
    }

    /// Bind on the first executed call. A skipped call must not activate a clock
    /// hook, and later calls can reuse the same port indices.
    pub(crate) fn bind_reference<B: SimBackend>(
        &mut self,
        instance: &str,
        reference: &celox_testbench::ComponentReference<
            B::Event,
            CompiledExpr,
            TestbenchTarget<SignalSlot, CompiledExpr>,
        >,
    ) -> Result<HostValue, String> {
        use veryl_component_sys::{PortDesc, PortDescDir, VRL_REF_MODPORT, VRL_REF_SIGNAL};
        let component = self
            .components
            .iter_mut()
            .find(|c| c.name == instance)
            .ok_or_else(|| format!("unknown component instance `{instance}`"))?;
        let mut ports = Vec::new();
        for member in &reference.members {
            let (interface, modport) = reference.modport.clone().unwrap_or_default();
            let (dir, role) = if member.clock {
                (PortDescDir::Clock, PortRole::Clock)
            } else if member.reset {
                (PortDescDir::Reset, PortRole::Reset)
            } else if member.input.is_some() {
                (PortDescDir::Input, PortRole::Data)
            } else {
                (PortDescDir::Output, PortRole::Data)
            };
            let desc = PortDesc {
                dir,
                width: member.width,
                dims: member.dims.clone(),
                unpacked_dims: Vec::new(),
                path: member.path.clone(),
                member: member.member.clone(),
                interface,
                modport,
            }
            .encode();
            if let Some(port) = component.host.reference_port(&desc) {
                ports.push(u64::from(port));
                continue;
            }
            let name = format!("$ref.{}", member.path);
            let port = if let Some(input) = &member.input {
                let port = component
                    .host
                    .add_port_role(&name, PortDir::Input, role, member.width);
                component.inputs.push(LiveInput {
                    port,
                    expr: input.clone(),
                    mask_source: Some(member.target.clone()),
                    invert_unknown_payload: false,
                    width: member.width as usize,
                });
                port
            } else {
                let port = component
                    .host
                    .add_port(&name, PortDir::Output, member.width);
                component.outputs.push(LiveOutput {
                    port,
                    name,
                    target: member.target.clone(),
                    rtl_driven: false,
                });
                port
            };
            let mut event_port = port;
            if let Some(event) = member.event {
                if let Some(existing) = component
                    .events
                    .iter()
                    .find(|e| e.event_id == event.id() && e.reset == member.reset)
                {
                    event_port = existing.port;
                } else {
                    component.events.push(LiveEvent {
                        event_id: event.id(),
                        port,
                        reset: member.reset,
                    });
                }
            } else if member.clock {
                return Err(format!("reference clock `{}` has no event", member.path));
            }
            component.host.bind_description(port, desc, event_port);
            ports.push(u64::from(port));
        }
        Ok(HostValue::Reference {
            ports,
            kind: if reference.modport.is_some() {
                VRL_REF_MODPORT
            } else {
                VRL_REF_SIGNAL
            },
        })
    }

    pub(crate) fn call_method<B: SimBackend>(
        &mut self,
        instance: &str,
        method: &str,
        args: &[HostValue],
        time: u64,
        backend: &mut B,
    ) -> Result<(HostValue, Vec<ComponentWrite>), String> {
        let Some(component) = self
            .components
            .iter_mut()
            .find(|component| component.name == instance)
        else {
            return Err(format!("unknown component instance `{instance}`"));
        };
        stage_component_inputs(component, backend);
        component.host.time = time;
        let result = component
            .instance
            .call_method(&mut component.host, method, args);
        drain_logs(component);
        let failures = component.host.take_failures();
        let writes = take_output_writes(component);
        match result {
            Some(value) if failures.is_empty() => Ok((value, writes)),
            None if failures.is_empty() => {
                Err(format!("component method `{instance}.{method}` failed"))
            }
            _ => Err(failures.join("\n")),
        }
    }

    pub(crate) fn finish_requested(&self) -> bool {
        self.components
            .iter()
            .any(|component| component.host.finish_requested())
    }

    pub(crate) fn finish(&mut self, time: u64) -> Result<(), String> {
        let mut failures = Vec::new();
        for component in &mut self.components {
            component.host.time = time;
            let failures_before = component.host.failures().len();
            let rc = component.instance.on_finish(&mut component.host);
            drain_logs(component);
            let mut component_failures = component.host.take_failures();
            if rc != 0 && failures_before == 0 && component_failures.is_empty() {
                component_failures.push(format!(
                    "component `{}` hook `on_finish` failed",
                    component.name
                ));
            }
            failures.extend(component_failures);
        }
        self.last_trace_values = self.trace_values();
        self.components.clear();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }
}

pub(crate) fn host_value_from_argument(
    value: TestbenchValue,
    width: usize,
    is_string: bool,
) -> HostValue {
    if let TestbenchValue::String(bytes) = &value {
        return HostValue::Str(String::from_utf8_lossy(bytes).into_owned());
    }
    let value = value.to_biguint();
    if is_string {
        let byte_len = width.div_ceil(8);
        let mut bytes = value.to_bytes_be();
        if bytes.len() < byte_len {
            let mut padded = vec![0; byte_len - bytes.len()];
            padded.extend(bytes);
            bytes = padded;
        }
        HostValue::Str(String::from_utf8_lossy(&bytes).into_owned())
    } else {
        let mut words: Vec<_> = value.iter_u64_digits().collect();
        words.resize(width.div_ceil(64).max(1), 0);
        HostValue::Bits {
            words,
            width: width as u32,
        }
    }
}

pub(crate) fn host_bits(value: &HostValue) -> Option<(num_bigint::BigUint, u32)> {
    let HostValue::Bits { words, width } = value else {
        return None;
    };
    let bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    Some((num_bigint::BigUint::from_bytes_le(&bytes), *width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_write_mask_tracks_only_the_current_callback() {
        let mut host = HostContext::new();
        let port = host.add_port("out", PortDir::Output, 80);
        assert_eq!(host.write_output_bits(port, 62, 4, &[0xf], None), 0);
        assert_eq!(host.write_output_bits(port, 0, 2, &[0], None), 0);
        assert_eq!(
            host.output_write_mask(port),
            Some(((0xfu128 << 62) | 3).into())
        );
        host.clear_output_dirty();
        assert!(!host.output_dirty_idx(port));
        assert_eq!(host.write_output_bits(port, 4, 4, &[0xa], None), 0);
        assert_eq!(host.output_write_mask(port), Some(0xf0u8.into()));

        host.svc_write_output(port, &[0, 0], None);
        assert_eq!(host.write_output_bits(port, 0, 1, &[1], None), 0);
        assert!(host.output_dirty_idx(port));
        assert_eq!(host.output_write_mask(port), None);
    }

    #[test]
    fn source_vcd_filters_injected_component_trace_descriptors_and_values() {
        use std::sync::Arc;
        struct EmptyModel;
        impl InjectedComponentHandler for EmptyModel {
            fn call(&self, _: InjectedCall) -> Result<InjectedResult, String> {
                Ok(InjectedResult::default())
            }
        }
        for (levels, target, expected_model, expected_other) in [
            (0, "Top.value", false, false),
            (0, "Top.other.state", false, true),
            (1, "Top", false, false),
            (0, "Top", true, true),
            (1, "Top.other", false, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("component.vcd");
            let source = format!(
                r#"module Top(output logic value);
                timeunit 1ps; timeprecision 1ps;
                initial begin $dumpfile("{}"); $dumpvars({levels}, {target}); value=1;
                    #1 $dumpall; #1 $dumpoff; #1 $dumpon; end
                endmodule"#,
                path.display()
            );
            let mut simulation = crate::Simulation::from_sv_sources(
                vec![(&source, std::path::Path::new("vcd.sv"))],
                "Top",
            )
            .build_interpreter()
            .unwrap();
            let mut definitions = InjectedComponents::new();
            definitions
                .insert("model", r#"{"kind":"method_only"}"#, Arc::new(EmptyModel))
                .unwrap();
            for (name, value) in [("model", 1u64), ("other", 42u64)] {
                let mut host = HostContext::new();
                host.label = name.into();
                let instance = ExternalInstance::create_injected(
                    definitions.get("model").unwrap().clone(),
                    &mut host,
                )
                .unwrap();
                host.trace_vars.push(host::HostTraceVar {
                    name: "state".into(),
                    width: 8,
                    words: vec![value],
                });
                simulation
                    .simulator
                    .components
                    .components
                    .push(LiveComponent {
                        name: name.into(),
                        instance,
                        host,
                        inputs: Vec::new(),
                        outputs: Vec::new(),
                        events: Vec::new(),
                        fire_count: 0,
                    });
            }
            simulation.run_until(4).unwrap();
            simulation.flush_vcd().unwrap();
            let text = std::fs::read_to_string(path).unwrap();
            assert_eq!(
                text.contains("$scope module Top.model $end"),
                expected_model,
                "{target}: {text}"
            );
            assert_eq!(
                text.contains("$scope module Top.other $end"),
                expected_other,
                "{target}: {text}"
            );
            if expected_other {
                assert!(
                    text.contains("b101010 "),
                    "wrong external value subset for {target}: {text}"
                );
            }
        }
    }

    #[test]
    fn manifest_without_parameters_rejects_supplied_parameter() {
        let manifest = veryl_metadata::ComponentManifest::parse(r#"{"kind":"method_only"}"#)
            .expect("valid component manifest");
        let descriptor = TestbenchComponent {
            instance: "component".into(),
            component: "paramless".into(),
            params: vec![(
                "UNKNOWN".into(),
                ComponentParameterValue::Bits {
                    words: vec![1],
                    width: 1,
                },
            )],
            connections: Vec::new(),
            is_var_form: true,
            source: None,
        };

        let error = validate_manifest(&descriptor, "paramless", &manifest).unwrap_err();
        assert!(
            error.contains("declares no parameter named `UNKNOWN`"),
            "{error}"
        );
    }
}
