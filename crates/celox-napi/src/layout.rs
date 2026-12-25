#[cfg(not(target_arch = "wasm32"))]
use celox::{InstanceHierarchy, NamedSignal, SignalRef, SignalSlot, get_byte_size};
use celox::{PortTypeKind, VariableKind};
#[cfg(not(target_arch = "wasm32"))]
use fxhash::FxHashMap as HashMap;
#[cfg(not(target_arch = "wasm32"))]
use serde::Serialize;

/// Layout information for a single signal, serialized to JS.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Serialize)]
pub struct SignalLayout {
    pub offset: usize,
    pub width: usize,
    pub byte_size: usize,
    pub is_4state: bool,
    pub direction: &'static str,
    pub type_kind: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub array_dims: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub array_element_stride: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub array_plane_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub associated_clock: Option<String>,
}

/// Hierarchical node with signals and children, serialized to JS.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Serialize)]
pub struct HierarchyNode {
    pub module_name: String,
    pub index: usize,
    pub indexed: bool,
    pub signals: HashMap<String, SignalLayout>,
    pub children: HashMap<String, Vec<HierarchyNode>>,
}

pub fn direction_str(var_kind: VariableKind) -> &'static str {
    match var_kind {
        VariableKind::Input => "input",
        VariableKind::Output => "output",
        VariableKind::Inout => "inout",
        VariableKind::Ref => "ref",
        _ => "internal",
    }
}

pub fn type_kind_str(type_kind: PortTypeKind) -> &'static str {
    match type_kind {
        PortTypeKind::Clock => "clock",
        PortTypeKind::ResetAsyncHigh => "reset_async_high",
        PortTypeKind::ResetAsyncLow => "reset_async_low",
        PortTypeKind::ResetSyncHigh => "reset_sync_high",
        PortTypeKind::ResetSyncLow => "reset_sync_low",
        PortTypeKind::Logic => "logic",
        PortTypeKind::Bit | PortTypeKind::Real | PortTypeKind::ShortReal => "bit",
        PortTypeKind::Other => "other",
        PortTypeKind::String => "string",
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_signal_layout_entry(
    ns: &NamedSignal,
    slot: SignalSlot,
    four_state_mode: bool,
) -> SignalLayout {
    let direction = direction_str(ns.info.var_kind);
    let type_kind = type_kind_str(ns.info.type_kind);
    let (width, array_dims) = if ns.info.array_dims.is_empty() {
        (slot.width, vec![])
    } else {
        let element_width = slot.width / ns.info.array_dims.iter().product::<usize>();
        (element_width, ns.info.array_dims.clone())
    };
    let (array_element_stride, array_plane_size) = slot
        .array_layout
        .map(|layout| (Some(layout.element_stride), Some(layout.plane_size)))
        .unwrap_or((None, None));

    SignalLayout {
        offset: slot.offset,
        width,
        byte_size: get_byte_size(width),
        is_4state: four_state_mode && slot.is_4state,
        direction,
        type_kind,
        array_dims,
        array_element_stride,
        array_plane_size,
        associated_clock: ns.associated_clock.clone(),
    }
}

/// Build a map of signal name -> layout info from named signals.
///
/// `four_state_mode`: whether the simulator is running in 4-state mode.
/// When false, `is_4state` is always reported as false (no mask space exists).
#[cfg(not(target_arch = "wasm32"))]
pub fn build_signal_layout(
    signals: &[NamedSignal],
    four_state_mode: bool,
    resolve: &impl Fn(SignalRef) -> SignalSlot,
) -> HashMap<String, SignalLayout> {
    let mut map = HashMap::default();
    for ns in signals {
        map.insert(
            ns.name.clone(),
            build_signal_layout_entry(ns, resolve(ns.signal), four_state_mode),
        );
    }
    map
}

/// Build a hierarchy node from an InstanceHierarchy.
#[cfg(not(target_arch = "wasm32"))]
pub fn build_hierarchy_node(
    h: &InstanceHierarchy,
    four_state: bool,
    resolve: &impl Fn(SignalRef) -> SignalSlot,
) -> HierarchyNode {
    let mut signals = HashMap::default();
    for ns in &h.signals {
        signals.insert(
            ns.name.clone(),
            build_signal_layout_entry(ns, resolve(ns.signal), four_state),
        );
    }

    let mut children = HashMap::default();
    for (name, instances) in &h.children {
        let nodes: Vec<HierarchyNode> = instances
            .iter()
            .map(|inst| build_hierarchy_node(inst, four_state, resolve))
            .collect();
        children.insert(name.clone(), nodes);
    }

    HierarchyNode {
        module_name: h.module_name.clone(),
        index: h.index,
        indexed: h.indexed,
        signals,
        children,
    }
}

/// Build a map of event name -> event ID from named events.
#[cfg(not(target_arch = "wasm32"))]
pub fn build_event_map<B>(events: &[celox::NamedEvent<B>]) -> HashMap<String, u32>
where
    B: celox::SimBackend,
{
    let mut map = HashMap::default();
    for ne in events {
        map.insert(ne.name.clone(), ne.id as u32);
    }
    map
}
