mod bank_layout;

use crate::{HashMap, HashSet};
pub use celox_design::PortTypeKind;
pub(crate) use celox_design::{
    AbsoluteAddrBase, BitAccess, FRAME_REGION, InstanceId, ModuleId, RegionedAbsoluteAddrBase,
    RegionedVarAddrBase, RuntimeSchema, SPARSE_WORKING_REGION, STABLE_REGION, VarAtomBase,
    WORKING_REGION,
};
#[cfg(test)]
pub(crate) use celox_design::{BinaryOp, UnaryOp};
#[cfg(feature = "host-runtime")]
pub(crate) use celox_design::{
    DisplaySizing, InitialStateData, InitialStateWriteRun, RuntimeEventKind, RuntimeEventSite,
};
pub use celox_frontend_core::shared::{
    FrontendLookup, InstancePath, SourceAddr, SourceVarId, VariableInfo, VariableKind,
};
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
use celox_runtime::{
    DesignReflection, ReflectionScope, ReflectionScopeId, ReflectionSignal, ReflectionSignalId,
    SignalDirection,
};
#[cfg(test)]
pub(crate) use celox_sir::{BasicBlock, SIRValue, inline_single_predecessor_jumps};
pub(crate) use celox_sir::{
    BlockId, ExecutionUnit, RegisterId, RegisterType, SIRInstruction, SIROffset, SIRTerminator,
    collect_exact_zero_registers,
};
use celox_testbench::TestbenchProgram;
use std::{fmt, ops::Deref, sync::Arc};

/// Source-independent identity of one elaborated state object.
pub type AbsoluteAddr = celox_design::StateAddr;
/// Source-independent state identity qualified by its storage region.
pub type RegionedAbsoluteAddr = celox_design::RegionedStateAddr;
pub type SirProgram = celox_sir::SirProgram<AbsoluteAddr, RegionedAbsoluteAddr>;

/// Source-facing metadata for one flattened runtime state object.
///
/// Storage metadata remains canonical in [`RuntimeDesign::semantic`]; this
/// record only retains the hierarchy and source properties needed for lookup,
/// diagnostics, testbench integration, and reflection.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RuntimeVariable {
    pub address: AbsoluteAddr,
    pub source_id: SourceVarId,
    pub path: Vec<String>,
    pub var_kind: VariableKind,
    pub signed: bool,
    /// Declared packed bounds, most significant dimension first.
    pub packed_ranges: Vec<(i128, i128)>,
    pub packed_dims: Vec<usize>,
    /// Declared unpacked bounds, in storage order; empty uses zero-based dimensions.
    pub unpacked_ranges: Vec<(i128, i128)>,
}

/// One elaborated runtime instance with direct state-address indices.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RuntimeInstance {
    pub id: InstanceId,
    pub module_id: ModuleId,
    pub module_name: String,
    pub path: InstancePath,
    pub display_path: Vec<String>,
    state_addresses: Vec<AbsoluteAddr>,
    source_variables: HashMap<SourceVarId, AbsoluteAddr>,
    path_index: HashMap<Vec<String>, Option<AbsoluteAddr>>,
}

impl RuntimeInstance {
    pub fn state_addresses(&self) -> &[AbsoluteAddr] {
        &self.state_addresses
    }

    /// The externally addressable names in this scope. An interface port
    /// can name storage in an enclosing instance (IEEE 1800-2023 25.5).
    #[cfg(feature = "host-runtime")]
    pub(crate) fn visible_paths(&self) -> impl Iterator<Item = (&[String], &AbsoluteAddr)> {
        self.path_index
            .iter()
            .filter_map(|(path, slot)| Some((path.as_slice(), slot.as_ref()?)))
    }

    /// Preserve declaration order for physical signals and break ties
    /// between names of the same storage deterministically.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn ordered_paths(&self) -> Vec<(&[String], &AbsoluteAddr)> {
        let mut names: Vec<_> = self.visible_paths().collect();
        names.sort_unstable_by_key(|(path, addr)| (*addr, *path));
        names
    }

    fn projected_paths(
        frontend: &FrontendLookup,
        instance_id: InstanceId,
        module: ModuleId,
    ) -> HashMap<Vec<String>, Option<AbsoluteAddr>> {
        frontend
            .module_var_path_index
            .get(&module)
            .into_iter()
            .flatten()
            .map(|(path, id)| {
                let address = id.and_then(|var_id| {
                    frontend.state_address(&SourceAddr {
                        instance_id,
                        var_id,
                    })
                });
                (path.clone(), address)
            })
            .collect()
    }

    pub fn resolves_path_to(&self, path: &[String], address: AbsoluteAddr) -> bool {
        self.path_index.get(path) == Some(&Some(address))
    }
}

/// Canonical runtime design model after frontend scheduling.
///
/// The semantic state table, hierarchy, paths, and source-facing variable
/// properties are projected into this model once. The compiler can then drop
/// [`FrontendLookup`] instead of retaining it beside a duplicate state table.
/// Scheduler preparation clones the runtime schema to bind its own entries.
/// Keep the much larger source tables shared, detaching only the tables
/// changed by a subsequent projection, private slot or state-image edit.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RuntimeDesign {
    semantic: Arc<celox_design::ElaboratedDesign<AbsoluteAddr>>,
    instances: Arc<HashMap<InstanceId, RuntimeInstance>>,
    instance_ids: Arc<HashMap<InstancePath, InstanceId>>,
    variables: Arc<HashMap<AbsoluteAddr, RuntimeVariable>>,
    package_instances: Arc<crate::HashSet<InstanceId>>,
    /// Source-declared lexical scopes used only by reflection. Keep the
    /// real-instance display path unchanged for lookup and VCD bookkeeping.
    reflection_instance_paths: Arc<std::collections::BTreeMap<InstanceId, Vec<String>>>,
    /// The root instance and next state object and source variable IDs.
    /// Projection fixes the hierarchy. Only testbench slots add IDs later.
    #[serde(skip)]
    next_testbench_ids: Option<(InstanceId, u32, u32)>,
}

impl std::ops::Deref for RuntimeDesign {
    type Target = celox_design::ElaboratedDesign<AbsoluteAddr>;

    fn deref(&self) -> &Self::Target {
        &self.semantic
    }
}

impl RuntimeDesign {
    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn set_event_kind_for_test(
        &mut self,
        address: AbsoluteAddr,
        kind: celox_design::DomainKind,
    ) {
        Arc::make_mut(&mut self.semantic)
            .state_objects
            .get_mut(&address)
            .unwrap()
            .kind = kind;
    }

    /// Add compiler-owned storage after source hierarchy projection. The slot
    /// remains an ordinary state object for layout, roots, images and snapshots.
    pub(crate) fn allocate_testbench_slot(
        &mut self,
        width: usize,
        is_string: bool,
    ) -> AbsoluteAddr {
        let (instance_id, object, source) = self.next_testbench_ids.unwrap_or_else(|| {
            let instance_id = *self
                .instances
                .keys()
                .min()
                .expect("testbench root instance");
            let object = self
                .semantic
                .state_objects
                .keys()
                .map(|a| a.var_id.0)
                .max()
                .unwrap_or(0)
                + 1;
            let source = self
                .variables
                .values()
                .map(|v| v.source_id.0)
                .max()
                .unwrap_or(0)
                + 1;
            (instance_id, object, source)
        });
        self.next_testbench_ids = Some((instance_id, object + 1, source + 1));
        let address = AbsoluteAddr {
            instance_id,
            var_id: celox_design::StateObjectId(object),
        };
        let source_id = SourceVarId(source);
        let path = vec![format!("__celox_tb_{object}")];
        Arc::make_mut(&mut self.semantic).state_objects.insert(
            address,
            celox_design::VariableMetadata {
                width: width.max(1),
                is_4state: false,
                kind: celox_design::DomainKind::Other,
                type_kind: celox_design::PortTypeKind::Bit,
                array_dims: vec![],
                value_kind: if is_string {
                    celox_design::ValueKind::StrRef
                } else {
                    Default::default()
                },
            },
        );
        Arc::make_mut(&mut self.variables).insert(
            address,
            RuntimeVariable {
                address,
                source_id,
                path,
                var_kind: VariableKind::Variable,
                signed: false,
                packed_ranges: Vec::new(),
                packed_dims: vec![width.max(1)],
                unpacked_ranges: vec![],
            },
        );
        let instance = Arc::make_mut(&mut self.instances)
            .get_mut(&instance_id)
            .unwrap();
        instance.state_addresses.push(address);
        instance.source_variables.insert(source_id, address);
        // Compiler storage is deliberately absent from source lookup and VCD.
        address
    }

    /// The frame layout uses these paths as keys when crossing backends.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn name_frame_slot(&mut self, address: AbsoluteAddr, name: String) {
        let variable = Arc::make_mut(&mut self.variables)
            .get_mut(&address)
            .unwrap();
        // Frontend temporaries can already have a projection path. Drop
        // that alias before giving the slot its portable frame key. Like
        // slots allocated here, private frame keys are not design signals.
        let instance = Arc::make_mut(&mut self.instances)
            .get_mut(&address.instance_id)
            .unwrap();
        if instance.resolves_path_to(&variable.path, address) {
            instance.path_index.remove(&variable.path);
        }
        variable.path = vec![name];
    }

    #[cfg(all(feature = "host-runtime", hotspot_jit))]
    pub(crate) fn resize_frame_slot(&mut self, address: AbsoluteAddr, width: usize) {
        Arc::make_mut(&mut self.semantic)
            .state_objects
            .get_mut(&address)
            .unwrap()
            .width = width;
        Arc::make_mut(&mut self.variables)
            .get_mut(&address)
            .unwrap()
            .packed_dims[0] = width;
    }

    /// Process control paths are also the portable state-file keys.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn allocate_process_slot(
        &mut self,
        process: usize,
        name: &str,
        width: usize,
    ) -> AbsoluteAddr {
        let address = self.allocate_testbench_slot(width, false);
        Arc::make_mut(&mut self.variables)
            .get_mut(&address)
            .unwrap()
            .path = vec![format!("$process[{process}]"), name.to_owned()];
        address
    }

    /// A four-state testbench slot: it keeps the unknown bits of what is
    /// stored in a four-state build.
    pub(crate) fn allocate_testbench_logic_slot(&mut self, width: usize) -> AbsoluteAddr {
        let address = self.allocate_testbench_slot(width, false);
        let object = Arc::make_mut(&mut self.semantic)
            .state_objects
            .get_mut(&address)
            .unwrap();
        object.is_4state = true;
        object.type_kind = celox_design::PortTypeKind::Logic;
        address
    }

    pub(crate) fn allocate_testbench_copy(&mut self, source: AbsoluteAddr) -> AbsoluteAddr {
        let info = self.semantic.state_objects[&source].clone();
        let address = self.allocate_testbench_slot(info.width, false);
        let design = Arc::make_mut(&mut self.semantic);
        design.state_objects.insert(address, info);
        if let Some(bits) = design.embedded_strings.get(&source) {
            design.embedded_strings.insert(address, bits.clone());
        }
        address
    }

    pub(crate) fn from_projection(
        semantic: celox_design::ElaboratedDesign<AbsoluteAddr>,
        frontend: FrontendLookup,
    ) -> Result<Self, DesignProjectionError> {
        let expected_count = frontend
            .instance_module
            .values()
            .map(|module_id| frontend.module_variables[module_id].len())
            .sum::<usize>();
        if semantic.state_objects.len() != expected_count {
            return Err(DesignProjectionError::StateObjectCount {
                design: semantic.state_objects.len(),
                frontend: expected_count,
            });
        }

        let mut instances = HashMap::default();
        let mut variables = HashMap::default();
        for (path, &instance_id) in &frontend.instance_ids {
            let module_id = frontend.instance_module[&instance_id];
            let module_variables = &frontend.module_variables[&module_id];
            let display_path = frontend.instance_path_segments(path);
            let mut state_addresses = Vec::with_capacity(module_variables.len());
            let mut source_variables = HashMap::default();

            for info in module_variables.values() {
                let source_address = SourceAddr {
                    instance_id,
                    var_id: info.id,
                };
                let Some(address) = frontend.state_address(&source_address) else {
                    return Err(DesignProjectionError::MissingStateProjection { source_address });
                };
                let Some(metadata) = semantic.state_objects.get(&address) else {
                    return Err(DesignProjectionError::MissingStateObject { address });
                };
                if metadata != &info.metadata {
                    return Err(DesignProjectionError::MetadataMismatch { address });
                }

                state_addresses.push(address);
                source_variables.insert(info.id, address);
                variables.insert(
                    address,
                    RuntimeVariable {
                        address,
                        source_id: info.id,
                        path: info.path.clone(),
                        var_kind: info.var_kind,
                        signed: info.signed,
                        packed_ranges: info.packed_ranges.clone(),
                        packed_dims: info.packed_dims.clone(),
                        unpacked_ranges: info.unpacked_ranges.clone(),
                    },
                );
            }

            state_addresses.sort_unstable();
            let path_index = RuntimeInstance::projected_paths(&frontend, instance_id, module_id);
            instances.insert(
                instance_id,
                RuntimeInstance {
                    id: instance_id,
                    module_id,
                    module_name: frontend
                        .module_names
                        .get(&module_id)
                        .cloned()
                        .unwrap_or_else(|| module_id.to_string()),
                    path: path.clone(),
                    display_path,
                    state_addresses,
                    source_variables,
                    path_index,
                },
            );
        }

        Self::assemble(semantic, frontend, instances, variables)
    }

    // A direct plan already gives every instance a distinct module and
    // lists variables in physical address order. Build both sides of the
    // projection at once. Imports have already been mapped to their owner.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn from_direct(
        mut semantic: celox_design::ElaboratedDesign<AbsoluteAddr>,
        mut frontend: FrontendLookup,
        ordered: impl Iterator<Item = (AbsoluteAddr, VariableInfo)>,
        capacity: usize,
    ) -> Result<Self, DesignProjectionError> {
        let mut instances = HashMap::default();
        instances.reserve(frontend.instance_ids.len());
        for (path, &id) in &frontend.instance_ids {
            let module_id = frontend.instance_module[&id];
            let module_name = frontend
                .module_names
                .remove(&module_id)
                .unwrap_or_else(|| module_id.to_string());
            instances.insert(
                id,
                RuntimeInstance {
                    id,
                    module_id,
                    module_name,
                    path: path.clone(),
                    display_path: frontend.instance_path_segments(path),
                    state_addresses: Vec::new(),
                    source_variables: HashMap::default(),
                    path_index: RuntimeInstance::projected_paths(&frontend, id, module_id),
                },
            );
        }
        let mut variables = HashMap::default();
        variables.reserve(capacity);
        semantic.state_objects.reserve(capacity);
        for (address, mut info) in ordered {
            let instance = instances.get_mut(&address.instance_id).ok_or_else(|| {
                DesignProjectionError::InvalidRuntimeDesign {
                    reason: format!("state address {address} has no instance"),
                }
            })?;
            instance.state_addresses.push(address);
            instance.source_variables.insert(info.id, address);
            if info.take_direct_visibility()
                && !semantic.events.sensed_signals.contains_key(&address)
            {
                instance
                    .path_index
                    .entry(info.path.clone())
                    .and_modify(|v| *v = None)
                    .or_insert(Some(address));
            }
            semantic.state_objects.insert(address, info.metadata);
            variables.insert(
                address,
                RuntimeVariable {
                    address,
                    source_id: info.id,
                    path: info.path,
                    var_kind: info.var_kind,
                    signed: info.signed,
                    packed_ranges: info.packed_ranges,
                    packed_dims: info.packed_dims,
                    unpacked_ranges: info.unpacked_ranges,
                },
            );
        }
        Self::assemble(semantic, frontend, instances, variables)
    }

    fn assemble(
        semantic: celox_design::ElaboratedDesign<AbsoluteAddr>,
        frontend: FrontendLookup,
        instances: HashMap<InstanceId, RuntimeInstance>,
        variables: HashMap<AbsoluteAddr, RuntimeVariable>,
    ) -> Result<Self, DesignProjectionError> {
        let design = Self {
            semantic: Arc::new(semantic),
            instances: Arc::new(instances),
            instance_ids: Arc::new(frontend.instance_ids),
            variables: Arc::new(variables),
            package_instances: Arc::new(frontend.package_instances),
            reflection_instance_paths: Default::default(),
            next_testbench_ids: None,
        };
        design
            .validate()
            .map_err(|reason| DesignProjectionError::InvalidRuntimeDesign { reason })?;
        Ok(design)
    }

    pub fn semantic(&self) -> &celox_design::ElaboratedDesign<AbsoluteAddr> {
        &self.semantic
    }

    pub(crate) fn set_reflection_instance_paths(
        &mut self,
        paths: std::collections::BTreeMap<InstanceId, Vec<String>>,
    ) {
        self.reflection_instance_paths = Arc::new(paths);
    }

    pub fn instances(&self) -> impl Iterator<Item = &RuntimeInstance> {
        self.instances.values()
    }

    /// Package state has its own scope and is not a child of the top module.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn is_package_instance(&self, id: InstanceId) -> bool {
        self.package_instances.contains(&id)
    }

    pub fn instance(&self, id: InstanceId) -> Option<&RuntimeInstance> {
        self.instances.get(&id)
    }

    pub fn instance_at_path(&self, path: &InstancePath) -> Option<&RuntimeInstance> {
        self.instance_ids
            .get(path)
            .and_then(|instance_id| self.instances.get(instance_id))
    }

    pub fn root_instance(&self) -> Option<&RuntimeInstance> {
        self.instance_at_path(&InstancePath(Vec::new()))
    }

    /// The instances of the design's top-level modules, by name: the root
    /// instance, or the instances below a root generated for several
    /// top-level modules (IEEE 1800-2023 23.3.1, see
    /// [`celox_design::ElaboratedDesign::hidden_root`]). What the user calls
    /// the design's top is one of these, never the generated root.
    pub fn top_instances(&self) -> Vec<&RuntimeInstance> {
        if !self.hidden_root {
            return self.root_instance().into_iter().collect();
        }
        let mut tops: Vec<_> = self
            .instances
            .values()
            .filter(|instance| {
                instance.path.0.len() == 1 && !self.package_instances.contains(&instance.id)
            })
            .collect();
        tops.sort_by(|left, right| left.path.0.cmp(&right.path.0));
        tops
    }

    /// Whether instance `id` is one of the [`Self::top_instances`].
    pub fn is_top_instance(&self, id: InstanceId) -> bool {
        self.top_instances()
            .iter()
            .any(|instance| instance.id == id)
    }

    pub fn variable(&self, address: &AbsoluteAddr) -> Option<&RuntimeVariable> {
        self.variables.get(address)
    }

    pub fn instance_variable(
        &self,
        instance_id: InstanceId,
        source_id: SourceVarId,
    ) -> Option<&RuntimeVariable> {
        let address = self
            .instances
            .get(&instance_id)?
            .source_variables
            .get(&source_id)?;
        self.variables.get(address)
    }

    pub fn variable_info(&self, address: &AbsoluteAddr) -> Option<VariableInfo> {
        let variable = self.variables.get(address)?;
        Some(VariableInfo {
            id: variable.source_id,
            path: variable.path.clone(),
            var_kind: variable.var_kind,
            signed: variable.signed,
            metadata: self.semantic.state_objects.get(address)?.clone(),
            packed_ranges: variable.packed_ranges.clone(),
            packed_dims: variable.packed_dims.clone(),
            unpacked_ranges: variable.unpacked_ranges.clone(),
        })
    }

    pub fn get_path(&self, address: &AbsoluteAddr) -> String {
        let Some(variable) = self.variables.get(address) else {
            return address.to_string();
        };
        let Some(instance) = self.instances.get(&address.instance_id) else {
            return address.to_string();
        };
        // The instance of package `p` is named `p::`, and its variables `p::v`.
        if self.package_instances.contains(&address.instance_id) {
            return format!(
                "{}{}",
                instance.display_path.join("."),
                variable.path.join(".")
            );
        }
        instance
            .display_path
            .iter()
            .chain(&variable.path)
            .cloned()
            .collect::<Vec<_>>()
            .join(".")
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.variables.len() != self.semantic.state_objects.len() {
            return Err(format!(
                "state variable count differs: design={} runtime={}",
                self.semantic.state_objects.len(),
                self.variables.len()
            ));
        }
        // The collector and portable reader rely on nonoverlapping
        // handles in increasing order, within this object's value plane.
        for (address, slots) in &self.semantic.embedded_strings {
            let valid = self
                .semantic
                .state_objects
                .get(address)
                .is_some_and(|object| {
                    object.value_kind == celox_design::ValueKind::Bits
                        && slots.windows(2).all(|pair| {
                            pair[0].saturating_add(celox_design::HANDLE_WIDTH) <= pair[1]
                        })
                        && slots.last().is_some_and(|bit| {
                            bit.checked_add(celox_design::HANDLE_WIDTH)
                                .is_some_and(|end| end <= object.width)
                        })
                });
            if !valid {
                return Err(format!("invalid string fields for {address:?}"));
            }
        }
        if self.instance_ids.len() != self.instances.len() {
            return Err(format!(
                "instance count differs: paths={} instances={}",
                self.instance_ids.len(),
                self.instances.len()
            ));
        }

        for (path, instance_id) in self.instance_ids.iter() {
            let instance = self.instances.get(instance_id).ok_or_else(|| {
                format!("instance path {path:?} references missing {instance_id}")
            })?;
            if instance.path != *path || instance.id != *instance_id {
                return Err(format!("instance path index disagrees for {instance_id}"));
            }
        }

        let mut indexed = 0;
        for (instance_id, instance) in self.instances.iter() {
            if instance.id != *instance_id {
                return Err(format!("instance map key disagrees for {instance_id}"));
            }
            if self.instance_ids.get(&instance.path) != Some(instance_id) {
                return Err(format!("missing path index for {instance_id}"));
            }
            if instance.state_addresses.len() != instance.source_variables.len() {
                return Err(format!(
                    "state/source variable count differs for {instance_id}"
                ));
            }
            if instance
                .state_addresses
                .windows(2)
                .any(|addresses| addresses[0] >= addresses[1])
            {
                return Err(format!(
                    "state addresses are not strictly sorted for {instance_id}"
                ));
            }

            indexed += instance.state_addresses.len();
            for address in &instance.state_addresses {
                if address.instance_id != *instance_id {
                    return Err(format!(
                        "state address {address} belongs to another instance"
                    ));
                }
                if !self.semantic.state_objects.contains_key(address) {
                    return Err(format!("state address {address} has no semantic metadata"));
                }
                let variable = self
                    .variables
                    .get(address)
                    .ok_or_else(|| format!("state address {address} has no runtime variable"))?;
                if variable.address != *address
                    || instance.source_variables.get(&variable.source_id) != Some(address)
                {
                    return Err(format!("source index disagrees for {address}"));
                }
            }

            for (path, address) in &instance.path_index {
                let Some(address) = address else {
                    continue;
                };
                let variable = self
                    .variables
                    .get(address)
                    .ok_or_else(|| format!("path index references missing {address}"))?;
                let valid = if address.instance_id == *instance_id {
                    variable.path == *path
                } else {
                    // Only a structured port may refer to an ancestor's storage.
                    path.len() > 1
                        && self
                            .instances
                            .get(&address.instance_id)
                            .is_some_and(|owner| instance.path.0.starts_with(&owner.path.0))
                };
                if !valid {
                    return Err(format!("path index disagrees for {address}"));
                }
            }
        }

        // Each instance lists distinct addresses belonging to that
        // instance, and every listed address exists in the variable map.
        // Equal counts prove complete coverage. Only search for a specific
        // missing address when reporting an incomplete design.
        if indexed == self.variables.len() {
            return Ok(());
        }
        for address in self.variables.keys() {
            let instance = self
                .instances
                .get(&address.instance_id)
                .ok_or_else(|| format!("runtime variable {address} references missing instance"))?;
            if instance.state_addresses.binary_search(address).is_err() {
                return Err(format!(
                    "runtime variable {address} is not indexed by instance"
                ));
            }
        }

        Ok(())
    }

    /// The directories the memory file loads of the code look relative
    /// names up in.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn memory_file_bases(&self) -> &[celox_design::MemoryFileBase] {
        &self.semantic.memory_file_bases
    }

    #[cfg(feature = "host-runtime")]
    pub(crate) fn memory_file_bases_mut(&mut self) -> &mut [celox_design::MemoryFileBase] {
        &mut Arc::make_mut(&mut self.semantic).memory_file_bases
    }

    /// The values the state starts with.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn initial_state(&self) -> &[celox_design::InitialStateValue<AbsoluteAddr>] {
        &self.semantic.initial_state
    }

    #[cfg(feature = "host-runtime")]
    pub(crate) fn take_initial_state(
        &mut self,
    ) -> Vec<celox_design::InitialStateValue<AbsoluteAddr>> {
        std::mem::take(&mut Arc::make_mut(&mut self.semantic).initial_state)
    }

    #[cfg(feature = "host-runtime")]
    pub(crate) fn restore_initial_state(
        &mut self,
        initial_state: Vec<celox_design::InitialStateValue<AbsoluteAddr>>,
    ) {
        Arc::make_mut(&mut self.semantic).initial_state = initial_state;
    }
}

/// Error returned when a path-based variable or event lookup fails.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AddrLookupError {
    #[error("Instance not found: {path}")]
    InstanceNotFound { path: String },
    #[error("Variable not found: {path}")]
    VariableNotFound { path: String },
    #[error("Ambiguous variable path: {path} — multiple variables share this path")]
    AmbiguousPath { path: String },
    #[error("Signal is not an event: {path}")]
    NotAnEvent { path: String },
    #[error(
        "Signal {path} was removed by dead store elimination; nothing in the design reads it, so declare it with `live_signal()` or use `DeadStorePolicy::Off`"
    )]
    DeadStoreEliminated { path: String },
}

/// Internal consistency failure while consuming the frontend projection into
/// the canonical runtime design.
#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum DesignProjectionError {
    #[error("state object count differs: design={design} frontend={frontend}")]
    StateObjectCount { design: usize, frontend: usize },
    #[error("missing state projection for {source_address}")]
    MissingStateProjection { source_address: SourceAddr },
    #[error("missing flattened state object {address}")]
    MissingStateObject { address: AbsoluteAddr },
    #[error("metadata differs for flattened state object {address}")]
    MetadataMismatch { address: AbsoluteAddr },
    #[error("invalid normalized runtime design: {reason}")]
    InvalidRuntimeDesign { reason: String },
}

#[cfg(feature = "host-runtime")]
pub type InitialMemoryWriteRun = InitialStateWriteRun;
#[cfg(feature = "host-runtime")]
pub type InitialMemoryData = InitialStateData;
pub type RuntimeErrorInfo<Addr = AbsoluteAddr> = celox_design::RuntimeErrorInfo<Addr>;

/// Source-independent metadata retained while a compiled design is executing.
///
/// Compiler-only SIR and layout requirements are deliberately absent. A
/// backend can therefore discard the compiler artifact after code generation.
#[derive(Clone)]
pub struct RuntimeProgram {
    pub design: RuntimeDesign,
    pub runtime_schema: RuntimeSchema<AbsoluteAddr>,
    pub testbench: Option<TestbenchProgram<AbsoluteAddr>>,
    /// Objects accessed by RTL before optimization. Retained so host-side
    /// testbench writes can distinguish private variables from hardware.
    pub(crate) rtl_accesses: HashSet<AbsoluteAddr>,
    /// The activation counters the compiled scheduler increments, in the
    /// order of their words (`SimulatorBuilder::activation_profile`);
    /// empty when it counts none. Only a host runtime reads them.
    #[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
    pub(crate) activation_sites: Vec<crate::ActivationSite>,
    /// Static scheduling choices and downgrade causes recorded alongside
    /// `activation_sites` when `activation_profile` is enabled.
    #[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
    pub(crate) scheduler_plan: Option<crate::SchedulerPlanReport>,
    /// All deferred records are nonfatal combinational actions with
    /// explicit flush records in the direct execution plan.
    #[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
    pub(crate) direct_comb_deferrals: bool,
}

/// Lowered SIR whose backend-independent optimization pipeline has not run.
#[derive(Clone, Debug)]
pub struct UnoptimizedSir {
    pub sir: SirProgram,
    pub layout_requirements: celox_state_layout::LayoutRequirements<AbsoluteAddr>,
    pub runtime: RuntimeProgram,
}

impl UnoptimizedSir {
    pub(crate) fn new(sir: SirProgram, runtime: RuntimeProgram) -> Self {
        Self {
            sir,
            layout_requirements: Default::default(),
            runtime,
        }
    }

    pub(crate) fn into_optimized(self) -> OptimizedSir {
        OptimizedSir::new(self.sir, self.runtime, self.layout_requirements)
    }
}

impl Deref for UnoptimizedSir {
    type Target = RuntimeProgram;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

/// A pre-layout compiler artifact whose SIR optimization pipeline has
/// completed successfully.
///
/// Construction is restricted to the compiler driver. Physical layout can
/// only be finalized from this phase, preventing unoptimized SIR from
/// accidentally entering a backend.
#[derive(Clone, Debug)]
pub struct OptimizedSir {
    pub sir: SirProgram,
    pub layout_requirements: celox_state_layout::LayoutRequirements<AbsoluteAddr>,
    pub(crate) runtime: RuntimeProgram,
}

impl OptimizedSir {
    pub(crate) fn new(
        mut sir: SirProgram,
        runtime: RuntimeProgram,
        layout_requirements: celox_state_layout::LayoutRequirements<AbsoluteAddr>,
    ) -> Self {
        // Frontend captures carry logical site IDs. Give every backend the
        // same nonzero fatal status, disjoint from positive loop/error codes.
        for unit in sir.units_mut() {
            for instruction in unit
                .blocks
                .values_mut()
                .flat_map(|block| &mut block.instructions)
            {
                if let SIRInstruction::CombCaptureEvent {
                    site_id,
                    fatal_error_code: Some(code),
                    ..
                } = instruction
                {
                    *code = celox_runtime::comb_fatal_code(*site_id);
                }
            }
        }
        Self {
            sir,
            layout_requirements,
            runtime,
        }
    }

    #[cfg(all(
        feature = "host-runtime",
        any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        )
    ))]
    pub(crate) fn into_runtime(self) -> RuntimeProgram {
        self.runtime
    }
}

impl Deref for OptimizedSir {
    type Target = RuntimeProgram;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

/// The runtime program of a simulator: its own, or the one of the laid-out
/// program its backend keeps, which it reads in place instead of a copy.
#[cfg(feature = "host-runtime")]
#[derive(Clone)]
pub(crate) enum SharedRuntime {
    Owned(std::sync::Arc<RuntimeProgram>),
    Shared(std::sync::Arc<LaidOutProgram>),
}

#[cfg(feature = "host-runtime")]
impl SharedRuntime {
    /// The program to change, a copy of its own from here on when it was
    /// shared.
    #[cfg(test)]
    pub(crate) fn to_mut(&mut self) -> &mut RuntimeProgram {
        if let Self::Shared(program) = self {
            *self = Self::Owned(std::sync::Arc::new(program.runtime().clone()));
        }
        match self {
            Self::Owned(program) => std::sync::Arc::make_mut(program),
            Self::Shared(_) => unreachable!("made owned above"),
        }
    }
}

#[cfg(feature = "host-runtime")]
impl std::ops::Deref for SharedRuntime {
    type Target = RuntimeProgram;

    fn deref(&self) -> &RuntimeProgram {
        match self {
            Self::Owned(program) => program,
            Self::Shared(program) => program.runtime(),
        }
    }
}

#[cfg(feature = "host-runtime")]
impl From<RuntimeProgram> for SharedRuntime {
    fn from(program: RuntimeProgram) -> Self {
        Self::Owned(std::sync::Arc::new(program))
    }
}

/// Optimized SIR whose physical state layout has been finalized.
///
/// Backend code generation accepts this artifact instead of a bare SIR value,
/// making it impossible to enter code generation before layout construction.
#[derive(Clone, Debug)]
pub struct LaidOutProgram {
    pub sir: SirProgram,
    /// Process entries that require the direct runtime's private service
    /// table. A compiled run must stop before waking one of these entries.
    #[cfg(feature = "host-runtime")]
    pub(crate) runtime_processes: HashSet<usize>,
    /// Single-driver observations whose read of the old value only counts
    /// changes. They still carry state, but cannot start a new change by
    /// themselves when settling the same inputs again.
    #[cfg(feature = "host-runtime")]
    pub(crate) idempotent_observations: HashSet<AbsoluteAddr>,
    /// Private invalidation bytes reserved by the direct JIT, by process.
    #[cfg(feature = "host-runtime")]
    pub(crate) wait_flags: HashMap<usize, AbsoluteAddr>,
    /// Identity copies that actually share a home in this layout. At tier
    /// transfer the source of the copy owns that home, even if its address
    /// sorts after the destination or the direct copy has been elided.
    #[cfg(hotspot_jit)]
    pub(crate) storage_aliases: HashMap<AbsoluteAddr, AbsoluteAddr>,
    pub(crate) runtime: RuntimeProgram,
    layout: crate::backend::MemoryLayout,
    /// Native-only generated process entries. Their SIR is expanded for one
    /// compilation at a time; `sir.processes` reserves their stable indices.
    #[cfg(feature = "host-runtime")]
    pub(crate) deferred_derived_edges: HashMap<usize, crate::derived_edge::DeferredEdge>,
    /// The cone sources of the settle ([`crate::settle::cone_source_homes`]),
    /// once the kernels are instrumented with them.
    pub(crate) cone_homes: Option<HashSet<usize>>,
    /// The bodies the compiled scheduler of a native image calls instead of
    /// inlining them, each compiled as a function of its own; the scheduler
    /// calls callee `i` as the native kernel
    /// [`crate::scheduler::CALLEE_PLACEHOLDER`]` + i`, which the backend
    /// binds to its slot.
    #[cfg(feature = "host-runtime")]
    pub(crate) scheduler_callees: Vec<ExecutionUnit<RegionedAbsoluteAddr>>,
    /// What the scheduler runs in each of [`Self::scheduler_callees`], as
    /// far as known: the work that first outlined it, which names its native
    /// function (and its perf map symbols).
    #[cfg(feature = "host-runtime")]
    pub(crate) scheduler_callee_roles: Vec<String>,
    /// What runs in the blocks of the compiled scheduler's unit
    /// (`scheduler::GeneratedUnit::block_roles`), which names its perf map
    /// symbols.
    #[cfg(feature = "host-runtime")]
    pub(crate) scheduler_block_roles: Vec<(usize, usize, String)>,
    /// The settle units carry the records and `$finish` flags of the
    /// compiled scheduler that calls them, so that the scheduler calls the
    /// settle's own code (`Plan::settle_instrumentation` in the scheduler).
    #[cfg(feature = "host-runtime")]
    pub(crate) settle_instrumented: bool,
}

impl LaidOutProgram {
    pub(crate) fn from_layout(
        sir: SirProgram,
        runtime: RuntimeProgram,
        layout: crate::backend::MemoryLayout,
    ) -> Self {
        Self {
            sir,
            runtime,
            layout,
            #[cfg(feature = "host-runtime")]
            deferred_derived_edges: HashMap::default(),
            #[cfg(feature = "host-runtime")]
            runtime_processes: HashSet::default(),
            #[cfg(feature = "host-runtime")]
            idempotent_observations: HashSet::default(),
            #[cfg(feature = "host-runtime")]
            wait_flags: HashMap::default(),
            #[cfg(hotspot_jit)]
            storage_aliases: HashMap::default(),
            cone_homes: None,
            #[cfg(feature = "host-runtime")]
            scheduler_callees: Vec::new(),
            #[cfg(feature = "host-runtime")]
            scheduler_callee_roles: Vec::new(),
            #[cfg(feature = "host-runtime")]
            scheduler_block_roles: Vec::new(),
            #[cfg(feature = "host-runtime")]
            settle_instrumented: false,
        }
    }

    /// A copy of the program whose function units keep their frames and
    /// effects but not their bodies, for the images that leave the units
    /// out: the units compile at their first call from the program itself.
    /// A large program's unit bodies are much of its size.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn clone_without_function_bodies(&self) -> Self {
        let celox_sir::SirProgram {
            updates,
            parallel,
            processes,
            functions,
        } = &self.sir;
        Self {
            sir: celox_sir::SirProgram {
                updates: updates.clone(),
                parallel: parallel.clone(),
                processes: processes.clone(),
                functions: functions
                    .iter()
                    .map(|function| celox_sir::FunctionUnit {
                        unit: celox_sir::ExecutionUnit {
                            entry_block_id: function.unit.entry_block_id,
                            blocks: Default::default(),
                            register_map: Default::default(),
                        },
                        frame: function.frame.clone(),
                        effects: std::sync::Arc::clone(&function.effects),
                    })
                    .collect(),
            },
            runtime: self.runtime.clone(),
            layout: self.layout.clone(),
            deferred_derived_edges: self.deferred_derived_edges.clone(),
            runtime_processes: self.runtime_processes.clone(),
            idempotent_observations: self.idempotent_observations.clone(),
            wait_flags: self.wait_flags.clone(),
            #[cfg(hotspot_jit)]
            storage_aliases: self.storage_aliases.clone(),
            cone_homes: self.cone_homes.clone(),
            scheduler_callees: self.scheduler_callees.clone(),
            scheduler_callee_roles: self.scheduler_callee_roles.clone(),
            scheduler_block_roles: self.scheduler_block_roles.clone(),
            settle_instrumented: self.settle_instrumented,
        }
    }

    /// Fail when a function unit makes a store that `backend` cannot compile
    /// in a callee yet:
    ///
    /// - a store with triggers, which compiled code would compare with the
    ///   value its object had at the callee's entry, not at the entry of the
    ///   caller's unit group as the interpreter does;
    /// - with `sparse`, a store to the sparse working region, whose dirty
    ///   state the native caller tracks only for its own stores.
    #[cfg(any(
        feature = "cranelift",
        feature = "wasm-runtime",
        all(
            feature = "host-runtime",
            any(
                target_arch = "x86_64",
                feature = "arm64-codegen",
                target_arch = "aarch64"
            )
        )
    ))]
    pub(crate) fn reject_unsupported_callee_stores(
        &self,
        backend: &str,
        sparse: bool,
    ) -> Result<(), crate::SimulatorError> {
        let reject = |what: &str| {
            Err(crate::CodegenError::message(format!(
                "the {backend} backend does not run {what} in function units yet"
            ))
            .into())
        };
        for function in &self.sir.functions {
            if !function.effects.triggers.is_empty() {
                return reject("triggered stores");
            }
            if sparse
                && function
                    .effects
                    .writes
                    .iter()
                    .any(|addr| addr.region == crate::ir::SPARSE_WORKING_REGION)
            {
                return reject("sparse working stores");
            }
        }
        Ok(())
    }

    /// Replace each call of an extern function of `unlinked`, indices of the
    /// runtime schema's extern functions that the design is built without
    /// (see [`crate::SimulatorBuilder::allow_unlinked_dpi_for_elaboration`]),
    /// by a run-time error naming its import: the block ends at the call.
    /// This is the one place that knows about unlinked imports, for every
    /// backend and every unit, the functions calls enter included, so no
    /// generated code reaches their slots of the extern table. Only a host
    /// build links imports (a target without the host runtime compiles to
    /// SIR and links none), so only it has unlinked ones.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn replace_unlinked_extern_calls(&mut self, unlinked: &[usize]) {
        if unlinked.is_empty() {
            return;
        }
        let schema = &mut self.runtime.runtime_schema;
        let first = schema
            .runtime_errors
            .keys()
            .copied()
            .max()
            .unwrap_or(0)
            .max(1999)
            + 1;
        let mut codes = HashMap::default();
        for (code, &index) in (first..).zip(unlinked) {
            let name = &schema.extern_functions[index].name;
            schema.runtime_errors.insert(
                code,
                celox_design::RuntimeErrorInfo {
                    message: format!(
                        "DPI-C import `{name}` was elaborated without its C body (allow_unlinked_dpi_for_elaboration) and cannot be called"
                    ),
                    signals: Vec::new(),
                },
            );
            codes.insert(index as u32, code);
        }
        fn cut(
            unit: &mut celox_sir::ExecutionUnit<RegionedAbsoluteAddr>,
            codes: &HashMap<u32, i64>,
        ) {
            let mut changed = false;
            for block in unit.blocks.values_mut() {
                let found = block.instructions.iter().position(|instruction| {
                    matches!(instruction, SIRInstruction::ExternCall { func, .. } if codes.contains_key(func))
                });
                if let Some(position) = found {
                    let SIRInstruction::ExternCall { func, .. } = &block.instructions[position]
                    else {
                        unreachable!("found an extern call")
                    };
                    block.terminator = celox_sir::SIRTerminator::Error(codes[func]);
                    block.instructions.truncate(position);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            // The blocks only the code after a call reached are left out.
            let mut reached = HashSet::default();
            let mut pending = vec![unit.entry_block_id];
            while let Some(id) = pending.pop() {
                if !reached.insert(id) {
                    continue;
                }
                match &unit.blocks[&id].terminator {
                    SIRTerminator::Jump(target, _) => pending.push(*target),
                    SIRTerminator::Branch {
                        true_block,
                        false_block,
                        ..
                    } => pending.extend([true_block.0, false_block.0]),
                    SIRTerminator::Switch { cases, default, .. } => {
                        pending.extend(cases.iter().map(|case| case.target));
                        pending.push(*default);
                    }
                    SIRTerminator::Return | SIRTerminator::Error(_) => {}
                }
            }
            unit.blocks.retain(|id, _| reached.contains(id));
        }
        for unit in self.sir.units_mut() {
            cut(unit, &codes);
        }
        for function in &mut self.sir.functions {
            cut(&mut function.unit, &codes);
        }
        // The compiled scheduler's callees are bodies it no longer inlines.
        #[cfg(feature = "host-runtime")]
        for callee in &mut self.scheduler_callees {
            cut(callee, &codes);
        }
        #[cfg(feature = "host-runtime")]
        let callees = self.scheduler_callees.iter();
        #[cfg(not(feature = "host-runtime"))]
        let callees = std::iter::empty();
        debug_assert!(
            self.sir
                .units()
                .chain(self.sir.functions.iter().map(|function| &function.unit))
                .chain(callees)
                .flat_map(|unit| unit.blocks.values())
                .flat_map(|block| &block.instructions)
                .all(|instruction| !matches!(
                    instruction,
                    SIRInstruction::ExternCall { func, .. } if codes.contains_key(func)
                )),
            "a call of an unlinked import is left"
        );
    }

    /// The units, with the layout and runtime metadata they are checked
    /// against, borrowed apart.
    pub(crate) fn split_mut(
        &mut self,
    ) -> (
        &mut SirProgram,
        &crate::backend::MemoryLayout,
        &RuntimeProgram,
    ) {
        (&mut self.sir, &self.layout, &self.runtime)
    }

    #[cfg(feature = "host-runtime")]
    pub(crate) fn enable_vcd_tracking(&mut self) {
        self.layout.enable_trace();
    }

    pub fn layout(&self) -> &crate::backend::MemoryLayout {
        &self.layout
    }

    /// Drop the settle marks of partitions whose bodies no longer touch the
    /// marked state ([`crate::settle::prune_stale_marks`]); before the units
    /// outside the settle are instrumented.
    pub(crate) fn prune_stale_marks(&mut self) {
        crate::settle::prune_stale_marks(&mut self.sir, &mut self.layout, &self.runtime);
    }

    /// Cross-check every partitioned settle (see
    /// [`celox_state_layout::SettleLayout::check`]).
    #[cfg(feature = "host-runtime")]
    pub(crate) fn set_settle_check(&mut self, check: bool) {
        if let Some(settle) = self.layout.settle.as_mut() {
            settle.check = check;
        }
    }

    pub fn runtime(&self) -> &RuntimeProgram {
        &self.runtime
    }

    pub fn into_runtime(self) -> RuntimeProgram {
        self.runtime
    }

    /// Separate runtime state from the layout needed to compile functions
    /// once the scheduler has been emitted.
    #[cfg(all(feature = "host-runtime", lazy_native_functions))]
    pub(crate) fn into_runtime_and_layout(self) -> (RuntimeProgram, crate::backend::MemoryLayout) {
        (self.runtime, self.layout)
    }

    /// Map every address whose stable home is shared with another address,
    /// such as a merged identity alias, to one representative of that home.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn shared_storage(&self) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
        let mut addresses = self.layout.offsets.iter().collect::<Vec<_>>();
        addresses.sort_unstable_by_key(|(address, offset)| (**offset, **address));
        let mut shared = HashMap::default();
        for pair in addresses.windows(2) {
            let [(first, first_offset), (address, offset)] = pair else {
                unreachable!("windows(2) yields pairs");
            };
            if first_offset == offset {
                let representative = shared.get(*first).copied().unwrap_or(**first);
                shared.insert(**address, representative);
            }
        }
        shared
    }

    /// Identity of the checkpointable state layout: the path, offset, width
    /// and state kind of every state object. Simulators with the same
    /// fingerprint can exchange checkpoints.
    pub fn state_fingerprint(&self) -> u64 {
        state_fingerprint(&self.layout, &self.runtime)
    }
}

/// Identity of the stable-region layout that checkpoints copy: the path,
/// offset, width and state kind of every state object. Two simulators with
/// the same fingerprint can exchange checkpoints.
pub(crate) fn state_fingerprint(
    layout: &crate::backend::MemoryLayout,
    program: &RuntimeProgram,
) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut objects: Vec<_> = layout
        .offsets
        .iter()
        .map(|(address, &offset)| {
            (
                offset,
                program.get_path(address),
                layout.widths.get(address).copied(),
                layout.is_4states.get(address).copied(),
            )
        })
        .collect();
    objects.sort_unstable();
    let mut hasher = std::hash::DefaultHasher::new();
    layout.total_size.hash(&mut hasher);
    layout.four_state.hash(&mut hasher);
    objects.hash(&mut hasher);
    hasher.finish()
}

impl Deref for LaidOutProgram {
    type Target = RuntimeProgram;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

impl fmt::Debug for RuntimeProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeProgram")
            .field("num_events", &self.design.events.len())
            .finish_non_exhaustive()
    }
}

impl OptimizedSir {
    /// Finalize the physical state layout using element-strided unpacked arrays
    /// where the program's access patterns allow them.
    pub fn into_laid_out(self, four_state: bool) -> LaidOutProgram {
        self.into_laid_out_with_mode(
            four_state,
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
        )
    }

    pub fn into_laid_out_with_mode(
        self,
        four_state: bool,
        mode: crate::backend::memory_layout::MemoryLayoutMode,
    ) -> LaidOutProgram {
        self.into_laid_out_with_options(four_state, mode, false)
    }

    /// As [`Self::into_laid_out_with_mode`]; with `defer_instrumentation`,
    /// the units outside the settle are left for the caller to instrument
    /// (`LaidOutProgram::prune_stale_marks`,
    /// `settle::instrument_processes_from`, `settle::instrument_ff_units`),
    /// after its dead-store elimination.
    pub fn into_laid_out_with_options(
        self,
        four_state: bool,
        mode: crate::backend::memory_layout::MemoryLayoutMode,
        defer_instrumentation: bool,
    ) -> LaidOutProgram {
        self.into_laid_out_image(four_state, mode, defer_instrumentation, false, 0)
    }

    pub(crate) fn into_laid_out_image(
        self,
        four_state: bool,
        mode: crate::backend::memory_layout::MemoryLayoutMode,
        defer_instrumentation: bool,
        record_waveforms: bool,
        scratch: usize,
    ) -> LaidOutProgram {
        let mut program = self;
        let observers = &program.runtime.runtime_schema.comb_observers;
        if !observers.is_empty() && !program.layout_requirements.is_empty() {
            let aliases = program.layout_requirements.state_aliases_mut();
            for addr in observers
                .iter()
                .flat_map(|observer| &observer.written_inputs)
            {
                aliases.remove(addr);
            }
            if !aliases.is_empty() {
                let observed_units = program.sir.updates.observe.iter().chain(
                    program
                        .sir
                        .parallel
                        .iter()
                        .flat_map(|parallel| parallel.observe.iter())
                        .map(|unit| &unit.unit),
                );
                remove_capture_store_aliases(observed_units, aliases);
            }
        }
        crate::optimizer::sir::retain_final_identity_aliases(&mut program, four_state);
        let mut layout = crate::backend::MemoryLayout::build_with_bounded_scratch(
            &program,
            four_state,
            mode,
            scratch,
            i32::MAX as usize,
            record_waveforms,
        );
        layout.settle = crate::settle::layout(&program, &layout);
        // Classify before alias stores disappear: an identity alias is a
        // combinational copy even once it only shares its source's storage.
        collect_comb_writes(&mut program);

        // Remove identity Stores for aliases validated by the layout
        let mut aliases = crate::HashMap::default();
        if !program.layout_requirements.is_empty() {
            let aliased: crate::HashMap<AbsoluteAddr, AbsoluteAddr> = program
                .layout_requirements
                .state_aliases()
                .iter()
                .filter(|(alias_addr, canonical_addr)| {
                    layout
                        .offsets
                        .get(alias_addr)
                        .zip(layout.offsets.get(canonical_addr))
                        .is_some_and(|(a, c)| a == c)
                })
                .map(|(&alias, &canonical)| (alias, canonical))
                .collect();
            if !aliased.is_empty() {
                crate::optimizer::sir::remove_final_identity_alias_stores(
                    &mut program,
                    &aliased,
                    four_state,
                );
                // Accesses through an alias whose element layout matches its
                // canonical address now name the canonical address.
                let redirected = aliased
                    .iter()
                    .filter(|(alias, canonical)| {
                        layout.unpacked_arrays.get(*alias) == layout.unpacked_arrays.get(*canonical)
                    })
                    .map(|(&alias, &canonical)| (alias, canonical))
                    .collect::<crate::HashMap<_, _>>();
                crate::optimizer::sir::redirect_final_alias_accesses(&mut program, &redirected);
            }
            aliases = aliased;
        }
        rebuild_rtl_writes(&mut program, &aliases);
        program.layout_requirements.clear();
        let OptimizedSir {
            sir,
            runtime,
            layout_requirements,
        } = program;
        debug_assert!(layout_requirements.is_empty());
        let mut laid_out = LaidOutProgram::from_layout(sir, runtime, layout);
        #[cfg(hotspot_jit)]
        {
            laid_out.storage_aliases = aliases;
        }
        if !defer_instrumentation {
            laid_out.prune_stale_marks();
            crate::settle::instrument(&mut laid_out);
        }
        laid_out
    }
}

/// Record the state objects written by combinational logic, including
/// identity aliases, whose stores are about to be removed, and the nets the
/// frontend inlined into their readers, which it listed.
fn collect_comb_writes(program: &mut OptimizedSir) {
    let mut comb_writes: crate::HashSet<AbsoluteAddr> = program
        .layout_requirements
        .state_aliases()
        .keys()
        .copied()
        .chain(program.runtime.runtime_schema.comb_writes.iter().copied())
        .collect();
    for unit in &program.sir.updates.observe {
        for block in unit.blocks.values() {
            for instruction in &block.instructions {
                comb_writes.extend(
                    known_objects(instruction.state_writes())
                        .map(RegionedAbsoluteAddr::absolute_addr),
                );
            }
        }
    }
    let persistent = &program.runtime.runtime_schema.persistent_comb_state;
    comb_writes.retain(|address| !persistent.contains(address));
    program.runtime.runtime_schema.comb_writes = comb_writes;
}

/// Rebuild the bits design code writes (`RuntimeSchema::rtl_writes`) from
/// the final units. An alias of `aliases` shares the storage of its
/// canonical address: a write through either writes both, so that a wait
/// on one of them is checked where design code writes the other.
fn rebuild_rtl_writes(
    program: &mut OptimizedSir,
    aliases: &crate::HashMap<AbsoluteAddr, AbsoluteAddr>,
) {
    let mut rtl_writes = crate::HashSet::default();
    for unit in program
        .sir
        .updates
        .observe
        .iter()
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units),
        )
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::FromInputs)
                .flat_map(|(_, units)| units),
        )
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Sample)
                .flat_map(|(_, units)| units),
        )
        .chain(
            program
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Publish)
                .flat_map(|(_, units)| units),
        )
        .chain(
            program
                .sir
                .parallel
                .iter()
                .flat_map(|parallel| parallel.units().map(|unit| &unit.unit)),
        )
        .chain(
            program
                .sir
                .processes
                .iter()
                .zip(&program.runtime.runtime_schema.processes)
                .filter(|(_, slots)| slots.kind != celox_design::ProcessKind::Callable)
                .map(|(unit, _)| unit),
        )
    {
        for block in unit.blocks.values() {
            for instruction in &block.instructions {
                // A dynamic access, or a call's, may write any bits.
                let whole = |address: AbsoluteAddr| {
                    program
                        .runtime
                        .design
                        .state_objects
                        .get(&address)
                        .and_then(|object| object.width.checked_sub(1))
                        .map(|msb| BitAccess::new(0, msb))
                };
                let mut insert = |address: AbsoluteAddr, access: Option<BitAccess>| {
                    if let Some(access) = access {
                        rtl_writes.insert(VarAtomBase {
                            id: address,
                            access,
                        });
                    }
                };
                match instruction.state_writes() {
                    celox_sir::StateAccess::Access(write) => {
                        let address = write.addr.absolute_addr();
                        let exact = write.offset.constant_bit_offset().and_then(|lsb| {
                            write
                                .width
                                .checked_sub(1)
                                .and_then(|tail| lsb.checked_add(tail))
                                .map(|msb| BitAccess::new(lsb, msb))
                        });
                        insert(address, exact.or_else(|| whole(address)));
                    }
                    access => {
                        for object in known_objects(access) {
                            insert(object.absolute_addr(), whole(object.absolute_addr()));
                        }
                    }
                }
            }
        }
    }
    if !aliases.is_empty() {
        // The addresses sharing each canonical address's storage, it too.
        let mut sharing: crate::HashMap<AbsoluteAddr, Vec<AbsoluteAddr>> =
            crate::HashMap::default();
        for (&alias, &canonical) in aliases {
            sharing
                .entry(canonical)
                .or_insert_with(|| vec![canonical])
                .push(alias);
        }
        let written: Vec<_> = rtl_writes.iter().copied().collect();
        for atom in written {
            let canonical = aliases.get(&atom.id).copied().unwrap_or(atom.id);
            for &shared in sharing.get(&canonical).into_iter().flatten() {
                rtl_writes.insert(VarAtomBase {
                    id: shared,
                    access: atom.access,
                });
            }
        }
    }
    program.runtime.runtime_schema.rtl_writes = rtl_writes;
}

impl RuntimeProgram {
    #[cfg(all(
        feature = "host-runtime",
        any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        )
    ))]
    pub(crate) fn build_design_reflection(
        &self,
        layout: &crate::backend::MemoryLayout,
    ) -> DesignReflection {
        struct ScopeSource {
            is_instance: bool,
            instance_id: InstanceId,
            name: String,
            full_name: String,
            parent_name: Option<String>,
            module_name: String,
        }

        let root_name = self
            .design
            .root_instance()
            .expect("top-level instance exists")
            .module_name
            .clone();
        // The root of several top-level modules is not a scope: each top is
        // a root scope of its own, as `vpi_iterate(vpiModule, NULL)` expects
        // (IEEE 1800-2023 23.3.1, 37.10).
        let hidden_root = self.design.hidden_root;
        // The full name of the scope at `segments` below the root; `None` for
        // the hidden root.
        let qualified = |segments: &[String]| -> Option<String> {
            if hidden_root {
                (!segments.is_empty()).then(|| segments.join("."))
            } else if segments.is_empty() {
                Some(root_name.clone())
            } else {
                Some(format!("{root_name}.{}", segments.join(".")))
            }
        };

        let mut scope_sources = self
            .design
            .instances()
            .filter_map(|instance| {
                let segments = self
                    .design
                    .reflection_instance_paths
                    .get(&instance.id)
                    .unwrap_or(&instance.display_path);
                let name = segments
                    .last()
                    .cloned()
                    .unwrap_or_else(|| root_name.clone());
                let full_name = qualified(segments)?;
                let parent_name = segments
                    .split_last()
                    .and_then(|(_, parents)| qualified(parents));
                Some(ScopeSource {
                    is_instance: true,
                    instance_id: instance.id,
                    name,
                    full_name,
                    parent_name,
                    module_name: instance.module_name.clone(),
                })
            })
            .collect::<Vec<_>>();
        // A module instance can own structured variables (interface members,
        // generate scopes, and aggregate members) without owning child module
        // instances. Retain their source path segments as navigable scopes.
        let real_scopes = scope_sources
            .iter()
            .map(|scope| (scope.full_name.clone(), scope.instance_id))
            .collect::<HashMap<_, _>>();
        let mut member_scopes = HashMap::default();
        let root_instance = self
            .design
            .root_instance()
            .expect("top-level instance exists")
            .id;
        // A generate block can contain only child instances, without a local
        // variable to create its scope. Materialize every declared prefix and
        // inherit its time scale from the nearest real enclosing instance.
        for segments in self.design.reflection_instance_paths.values() {
            let mut owner = root_instance;
            for depth in 1..segments.len() {
                let full_name = qualified(&segments[..depth]).expect("a scope below the root");
                if let Some(&instance) = real_scopes.get(&full_name) {
                    owner = instance;
                    continue;
                }
                let parent_name = qualified(&segments[..depth - 1]);
                member_scopes
                    .entry(full_name.clone())
                    .or_insert_with(|| ScopeSource {
                        is_instance: false,
                        instance_id: owner,
                        name: segments[depth - 1].clone(),
                        full_name,
                        parent_name,
                        module_name: String::new(),
                    });
            }
        }
        for scope in &scope_sources {
            let instance = self.design.instance(scope.instance_id).unwrap();
            for (path, _) in instance.visible_paths() {
                for depth in 1..path.len() {
                    let full_name = format!("{}.{}", scope.full_name, path[..depth].join("."));
                    if real_scopes.contains_key(&full_name) {
                        continue;
                    }
                    let parent_name = if depth == 1 {
                        scope.full_name.clone()
                    } else {
                        format!("{}.{}", scope.full_name, path[..depth - 1].join("."))
                    };
                    member_scopes
                        .entry(full_name.clone())
                        .or_insert_with(|| ScopeSource {
                            is_instance: false,
                            instance_id: scope.instance_id,
                            name: path[depth - 1].clone(),
                            full_name,
                            parent_name: Some(parent_name),
                            module_name: String::new(),
                        });
                }
            }
        }
        scope_sources.extend(member_scopes.into_values());
        scope_sources.sort_by(|left, right| left.full_name.cmp(&right.full_name));

        let scope_ids = scope_sources
            .iter()
            .enumerate()
            .map(|(index, scope)| {
                (
                    scope.full_name.clone(),
                    ReflectionScopeId(u32::try_from(index).expect("scope count exceeds u32")),
                )
            })
            .collect::<HashMap<_, _>>();
        let mut scopes = scope_sources
            .iter()
            .map(|scope| ReflectionScope {
                name: scope.name.clone(),
                full_name: scope.full_name.clone(),
                module_name: scope.module_name.clone(),
                time_scale: self
                    .design
                    .instance_time_scales
                    .get(&scope.instance_id)
                    .copied()
                    .unwrap_or_default(),
                parent: scope.parent_name.as_ref().map(|parent| scope_ids[parent]),
                children: Vec::new(),
                signals: Vec::new(),
                package: scope.is_instance && self.design.is_package_instance(scope.instance_id),
            })
            .collect::<Vec<_>>();
        let child_parents = scopes
            .iter()
            .enumerate()
            .filter_map(|(index, scope)| {
                scope.parent.map(|parent| {
                    (
                        parent,
                        ReflectionScopeId(u32::try_from(index).expect("scope count exceeds u32")),
                    )
                })
            })
            .collect::<Vec<_>>();
        for (parent, child) in child_parents {
            scopes[parent.0 as usize].children.push(child);
        }

        let event_kinds = self.design.event_kinds();
        let mut signals = Vec::new();
        for scope in scope_sources.iter().filter(|scope| scope.is_instance) {
            let instance = self.design.instance(scope.instance_id).unwrap();
            for (path, state_address) in instance.visible_paths() {
                let variable = self.design.variable(state_address).unwrap();
                if variable.var_kind == VariableKind::Constant {
                    continue;
                }
                let metadata = &self.design.state_objects[state_address];
                let (name, parents) = path
                    .split_last()
                    .expect("visible variable has a source path");
                let parent_name = if parents.is_empty() {
                    scope.full_name.clone()
                } else {
                    format!("{}.{}", scope.full_name, parents.join("."))
                };
                let array_layout =
                    layout
                        .unpacked_arrays
                        .get(state_address)
                        .map(|array| SignalArrayLayout {
                            element_width: array.element_width,
                            element_count: array.element_count,
                            element_stride: array.element_stride,
                            plane_size: array.plane_size,
                        });
                let direction = match variable.var_kind {
                    _ if state_address.instance_id != instance.id => SignalDirection::Input,
                    VariableKind::Input => SignalDirection::Input,
                    VariableKind::Output => SignalDirection::Output,
                    VariableKind::Inout => SignalDirection::Inout,
                    _ => SignalDirection::Internal,
                };
                signals.push(ReflectionSignal {
                    is_parameter: variable.var_kind == VariableKind::Parameter,
                    full_name: format!("{parent_name}.{name}"),
                    name: name.clone(),
                    parent: scope_ids[&parent_name],
                    state_address: *state_address,
                    signal: SignalSlot {
                        offset: layout.offsets[state_address],
                        width: layout.widths[state_address],
                        is_4state: layout.is_4states[state_address],
                        array_layout,
                    },
                    direction,
                    // Infer an edge only for the source of a canonical domain.
                    // Downstream ordinary copies are separate writable objects;
                    // treating them as event aliases would let VPI deposits and
                    // forces drive their upstream clock/reset.
                    domain_kind: if metadata.kind == celox_design::DomainKind::Other
                        && self.design.events.canonical(*state_address) == *state_address
                    {
                        event_kinds
                            .get(state_address)
                            .copied()
                            .unwrap_or(metadata.kind)
                    } else {
                        metadata.kind
                    },
                    signed: variable.signed,
                    packed_dims: variable.packed_dims.clone(),
                    unpacked_ranges: if variable.unpacked_ranges.is_empty() {
                        metadata
                            .array_dims
                            .iter()
                            .map(|size| (0, *size as i128 - 1))
                            .collect()
                    } else {
                        variable.unpacked_ranges.clone()
                    },
                    unpacked_dims: metadata.array_dims.clone(),
                    type_kind: metadata.type_kind,
                });
            }
        }
        signals.sort_by(|left, right| left.full_name.cmp(&right.full_name));
        for (index, signal) in signals.iter().enumerate() {
            scopes[signal.parent.0 as usize]
                .signals
                .push(ReflectionSignalId(
                    u32::try_from(index).expect("signal count exceeds u32"),
                ));
        }
        let reflection = DesignReflection::new(scopes, signals);
        debug_assert!(reflection.validate().is_ok());
        reflection
    }

    pub(crate) fn from_scheduled(
        scheduled: celox_frontend_core::ScheduledRtl,
    ) -> Result<(SirProgram, Self), DesignProjectionError> {
        debug_assert!(
            scheduled.sir.calls_summarized(),
            "the program's call effects are stale"
        );
        let design = RuntimeDesign::from_projection(scheduled.design, scheduled.frontend_lookup)?;
        let rtl_accesses = {
            let mut rtl_accesses = HashSet::default();
            for unit in scheduled
                .sir
                .updates
                .observe
                .iter()
                .chain(
                    scheduled
                        .sir
                        .updates
                        .groups(celox_sir::UpdateEntry::Transition)
                        .flat_map(|(_, units)| units),
                )
                .chain(
                    scheduled
                        .sir
                        .updates
                        .groups(celox_sir::UpdateEntry::FromInputs)
                        .flat_map(|(_, units)| units),
                )
                .chain(
                    scheduled
                        .sir
                        .updates
                        .groups(celox_sir::UpdateEntry::Sample)
                        .flat_map(|(_, units)| units),
                )
                .chain(
                    scheduled
                        .sir
                        .updates
                        .groups(celox_sir::UpdateEntry::Publish)
                        .flat_map(|(_, units)| units),
                )
                .chain(scheduled.sir.processes.iter())
            {
                for inst in unit.blocks.values().flat_map(|block| &block.instructions) {
                    match inst {
                        SIRInstruction::Call { effects, .. } => rtl_accesses.extend(
                            effects
                                .reads
                                .iter()
                                .chain(&effects.writes)
                                .map(|addr| addr.absolute_addr()),
                        ),
                        SIRInstruction::Load(_, addr, ..) | SIRInstruction::Store(addr, ..) => {
                            rtl_accesses.insert(addr.absolute_addr());
                        }
                        SIRInstruction::Commit(src, dst, ..) => {
                            rtl_accesses.insert(src.absolute_addr());
                            rtl_accesses.insert(dst.absolute_addr());
                        }
                        SIRInstruction::Imm(..)
                        | SIRInstruction::Binary(..)
                        | SIRInstruction::Unary(..)
                        | SIRInstruction::Concat(..)
                        | SIRInstruction::Slice(..)
                        | SIRInstruction::Mux(..)
                        | SIRInstruction::RuntimeEvent { .. }
                        | SIRInstruction::CombCaptureEvent { .. }
                        | SIRInstruction::CombCaptureEnableIfChanged { .. }
                        | SIRInstruction::ExternCall { .. } => {}
                    }
                }
            }
            rtl_accesses
        };
        Ok((
            scheduled.sir,
            Self {
                design,
                runtime_schema: scheduled.runtime_schema,
                testbench: None,
                rtl_accesses,
                activation_sites: Vec::new(),
                scheduler_plan: None,
                direct_comb_deferrals: false,
            },
        ))
    }

    /// Resolve an exact reflected hierarchy path without guessing where module
    /// instance paths end and interface/member paths begin.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn hierarchical_signal_addr(&self, path: &str) -> Option<AbsoluteAddr> {
        self.hierarchical_signal(path).map(|(_, addr)| addr)
    }

    /// Include the instance through which the caller selected the signal.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn hierarchical_signal(&self, path: &str) -> Option<(InstanceId, AbsoluteAddr)> {
        let root = &self.design.root_instance()?.module_name;
        let mut found = None;
        for instance in self.design.instances() {
            // Paths begin at a top, not at the root of several (23.3.1).
            let prefix = if self.design.hidden_root {
                instance.display_path.join(".")
            } else if instance.display_path.is_empty() {
                root.clone()
            } else {
                format!("{root}.{}", instance.display_path.join("."))
            };
            for (name, address) in instance.visible_paths() {
                if format!("{prefix}.{}", name.join(".")) == path {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((instance.id, *address));
                }
            }
        }
        found
    }

    pub fn get_addr(
        &self,
        instance_path: &[(&str, usize)],
        var_path: &[&str],
    ) -> Result<AbsoluteAddr, AddrLookupError> {
        let found = self.instance_addr(instance_path, var_path);
        // `p::v` at the top names variable `v` of package `p`, which lives in
        // the package's instance outside the hierarchy.
        // An escaped name may contain `::` itself, so try each prefix.
        if let (Err(AddrLookupError::VariableNotFound { .. }), [], [name]) =
            (&found, instance_path, var_path)
        {
            for (index, _) in name.match_indices("::") {
                let (package, variable) = (&name[..index + 2], &name[index + 2..]);
                if let Ok(address) = self.instance_addr(&[(package, 0)], &[variable]) {
                    return Ok(address);
                }
            }
        }
        found
    }

    fn instance_addr(
        &self,
        instance_path: &[(&str, usize)],
        var_path: &[&str],
    ) -> Result<AbsoluteAddr, AddrLookupError> {
        let instance_path: Vec<(String, usize)> = instance_path
            .iter()
            .map(|(name, index)| ((*name).to_string(), *index))
            .collect();
        let instance = self
            .design
            .instance_at_path(&InstancePath(instance_path.clone()))
            .ok_or_else(|| AddrLookupError::InstanceNotFound {
                path: instance_path
                    .iter()
                    .map(|(s, i)| format!("{}[{}]", s, i))
                    .collect::<Vec<_>>()
                    .join("."),
            })?;
        let target_path = var_path
            .iter()
            .map(|segment| (*segment).to_string())
            .collect::<Vec<_>>();
        let path_str = var_path.join(".");
        // Signal enumeration joins a structured member path with dots.
        // Keep exact identifiers (including escaped names) first.
        let entry = match instance.path_index.get(&target_path) {
            Some(entry) => entry,
            None if var_path.len() == 1 && path_str.contains('.') => {
                let mut candidates = instance
                    .path_index
                    .iter()
                    .filter(|(path, _)| path.len() > 1 && path.join(".") == path_str);
                let Some((_, entry)) = candidates.next() else {
                    return Err(AddrLookupError::VariableNotFound { path: path_str });
                };
                if candidates.next().is_some() {
                    return Err(AddrLookupError::AmbiguousPath { path: path_str });
                }
                entry
            }
            None => return Err(AddrLookupError::VariableNotFound { path: path_str }),
        };
        entry
            .as_ref()
            .copied()
            .ok_or(AddrLookupError::AmbiguousPath { path: path_str })
    }

    pub fn get_path(&self, addr: &AbsoluteAddr) -> String {
        self.design.get_path(addr)
    }

    pub fn get_variable_info(&self, addr: &AbsoluteAddr) -> Option<VariableInfo> {
        self.design.variable_info(addr)
    }

    pub fn num_events(&self) -> usize {
        self.design.events.len()
    }
}

impl OptimizedSir {
    /// Collect the set of `AbsoluteAddr` values that are accessed in the working
    /// region (region != STABLE). These are the only variables that need working
    /// region space.
    pub fn collect_working_region_addrs(&self) -> crate::HashSet<AbsoluteAddr> {
        debug_assert!(
            self.sir.calls_summarized(),
            "the program's call effects are stale"
        );
        working_region_addrs(self.ff_units())
    }

    /// Every unit that may touch FF staging state: the sequential FF groups
    /// and every lane-partitioned FF kernel.
    fn ff_units(&self) -> impl Iterator<Item = &ExecutionUnit<RegionedAbsoluteAddr>> {
        self.sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
            .map(|(_, units)| units)
            .chain(
                self.sir
                    .updates
                    .groups(celox_sir::UpdateEntry::FromInputs)
                    .map(|(_, units)| units),
            )
            .chain(
                self.sir
                    .updates
                    .groups(celox_sir::UpdateEntry::Sample)
                    .map(|(_, units)| units),
            )
            .chain(
                self.sir
                    .updates
                    .groups(celox_sir::UpdateEntry::Publish)
                    .map(|(_, units)| units),
            )
            .flatten()
            .chain(self.sir.parallel.iter().flat_map(|parallel| {
                parallel
                    .events
                    .values()
                    .flat_map(|kernel| kernel.units().map(|unit| &unit.unit))
            }))
    }

    pub fn collect_sparse_working_region_addrs(&self) -> crate::HashSet<AbsoluteAddr> {
        let mut addrs = crate::HashSet::default();
        let parallel_units = self.sir.parallel.iter().flat_map(|parallel| {
            parallel
                .events
                .values()
                .flat_map(|kernel| kernel.units().map(|unit| &unit.unit))
        });
        for eu in self
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
            .map(|(_, units)| units)
            .chain(
                self.sir
                    .updates
                    .groups(celox_sir::UpdateEntry::FromInputs)
                    .map(|(_, units)| units),
            )
            .chain(
                self.sir
                    .updates
                    .groups(celox_sir::UpdateEntry::Sample)
                    .map(|(_, units)| units),
            )
            .flatten()
            .chain(parallel_units)
        {
            for block in eu.blocks.values() {
                for inst in &block.instructions {
                    // A Store, or a call that may store on an FF's behalf.
                    // A Commit only publishes sparse next state.
                    if matches!(inst, SIRInstruction::Commit(..)) {
                        continue;
                    }
                    addrs.extend(
                        known_objects(inst.state_writes())
                            .filter(|addr| addr.region == SPARSE_WORKING_REGION)
                            .map(RegionedAbsoluteAddr::absolute_addr),
                    );
                }
            }
        }
        addrs
    }

    /// Rank of every state home in the order the per-tick code first
    /// accesses it.
    ///
    /// Serial designs with many clocks place their sampled levels in event
    /// order. FF destinations are grouped in commit order so that
    /// the registers an apply unit commits one after the other are
    /// contiguous, and in the same order, in the stable and the working
    /// region ([`crate::settle::instrument_ff_units`] then commits them word by
    /// word). Lane-partitioned kernels are visited lane by lane, so the
    /// homes one lane works on are contiguous. The sequential kernels
    /// follow, which ranks homes only they touch and orders single-threaded
    /// programs. Shared scalar read banks take precedence so a bounded indexed
    /// load can address their stable homes directly.
    pub(crate) fn access_rank(
        &self,
        working: &HashSet<AbsoluteAddr>,
    ) -> HashMap<AbsoluteAddr, u32> {
        fn ordered_blocks(
            unit: &ExecutionUnit<RegionedAbsoluteAddr>,
        ) -> Vec<&celox_sir::BasicBlock<RegionedAbsoluteAddr>> {
            let mut blocks = unit.blocks.iter().collect::<Vec<_>>();
            blocks.sort_unstable_by_key(|(id, _)| (**id != unit.entry_block_id, **id));
            blocks.into_iter().map(|(_, block)| block).collect()
        }
        // Within a unit, registers with the same readers in the partitioned
        // settle are neighbours: a word of them needs one change test.
        let readers: HashMap<AbsoluteAddr, &[u32]> = self
            .runtime_schema
            .settle_partitions
            .as_ref()
            .map(|settle| {
                settle
                    .marks
                    .iter()
                    .map(|(address, partitions)| (*address, partitions.as_slice()))
                    .collect()
            })
            .unwrap_or_default();
        let visit_commits = |unit: &ExecutionUnit<RegionedAbsoluteAddr>,
                             rank: &mut HashMap<AbsoluteAddr, u32>| {
            let mut committed: Vec<AbsoluteAddr> = ordered_blocks(unit)
                .into_iter()
                .flat_map(|block| &block.instructions)
                .filter_map(|instruction| match instruction {
                    SIRInstruction::Commit(_, destination, ..) => Some(destination.absolute_addr()),
                    _ => None,
                })
                .collect();
            committed.sort_by_key(|address| readers.get(address).copied().unwrap_or(&[]));
            for address in committed {
                let next = u32::try_from(rank.len()).unwrap_or(u32::MAX);
                rank.entry(address).or_insert(next);
            }
        };
        fn visit(
            unit: &ExecutionUnit<RegionedAbsoluteAddr>,
            rank: &mut HashMap<AbsoluteAddr, u32>,
        ) {
            for block in ordered_blocks(unit) {
                for instruction in &block.instructions {
                    // A call ranks what it reads, then what it writes.
                    let reads = known_objects(instruction.state_reads());
                    let writes = known_objects(instruction.state_writes());
                    for address in reads.chain(writes) {
                        let next = u32::try_from(rank.len()).unwrap_or(u32::MAX);
                        rank.entry(address.absolute_addr()).or_insert(next);
                    }
                }
            }
        }
        fn sorted_values<'a, V: 'a>(
            groups: impl IntoIterator<Item = (&'a AbsoluteAddr, &'a V)>,
        ) -> impl Iterator<Item = &'a V> {
            let mut groups = groups.into_iter().collect::<Vec<_>>();
            groups.sort_unstable_by_key(|(addr, _)| **addr);
            groups.into_iter().map(|(_, v)| v)
        }
        let mut rank = HashMap::default();
        // The serial scheduler samples large clock sets together in event order.
        let events = self
            .design
            .events
            .execution_order(self.sir.updates.events.keys().copied());
        if self
            .sir
            .parallel
            .as_ref()
            .is_none_or(|p| p.observe.is_empty() && p.events.is_empty())
            && events.len() >= 8
        {
            for signal in events {
                let next = u32::try_from(rank.len()).unwrap_or(u32::MAX);
                rank.entry(signal).or_insert(next);
            }
        }
        if let Some(parallel) = &self.sir.parallel {
            let units = parallel
                .observe
                .iter()
                .chain(sorted_values(&parallel.events).flat_map(|kernel| kernel.units()))
                .collect::<Vec<_>>();
            for lane in 0..parallel.lanes {
                for unit in units.iter().filter(|unit| unit.lane == lane) {
                    visit(&unit.unit, &mut rank);
                }
            }
        }
        for unit in sorted_values(self.sir.updates.groups(celox_sir::UpdateEntry::Transition))
            .chain(sorted_values(
                self.sir.updates.groups(celox_sir::UpdateEntry::FromInputs),
            ))
            .chain(sorted_values(
                self.sir.updates.groups(celox_sir::UpdateEntry::Publish),
            ))
            .flatten()
        {
            visit_commits(unit, &mut rank);
        }
        for unit in self
            .sir
            .updates
            .observe
            .iter()
            .chain(
                sorted_values(self.sir.updates.groups(celox_sir::UpdateEntry::Transition))
                    .flatten(),
            )
            .chain(sorted_values(self.sir.updates.groups(celox_sir::UpdateEntry::Sample)).flatten())
            .chain(
                sorted_values(self.sir.updates.groups(celox_sir::UpdateEntry::Publish)).flatten(),
            )
        {
            visit(unit, &mut rank);
        }
        if self.runtime_schema.settle_partitions.is_some() {
            rank_working_pairs(&mut rank, working);
        }
        bank_layout::rank_shared_banks(self, &mut rank);
        rank
    }

    /// Writer lanes of every state home in the lane-partitioned kernels.
    pub(crate) fn lane_writers(&self) -> celox_state_layout::LaneWriters<AbsoluteAddr> {
        let mut writers = celox_state_layout::LaneWriters::default();
        let Some(parallel) = &self.sir.parallel else {
            return writers;
        };
        for unit in parallel.units() {
            let bit = 1u64 << unit.lane.min(63);
            for block in unit.unit.blocks.values() {
                for instruction in &block.instructions {
                    for destination in known_objects(instruction.state_writes()) {
                        let homes = match destination.region {
                            STABLE_REGION => &mut writers.stable,
                            SPARSE_WORKING_REGION => &mut writers.sparse,
                            _ => &mut writers.working,
                        };
                        *homes.entry(destination.absolute_addr()).or_default() |= bit;
                    }
                }
            }
        }
        writers
    }
}

/// The objects `access` may touch. Layout and the inventories it is built
/// from see units before any native kernel exists (the backends and the
/// compiled scheduler generate them later). Only a value change point may
/// touch state no list names there: it stands for the host, whose writes
/// are not the program's.
fn known_objects(
    access: celox_sir::StateAccess<'_, RegionedAbsoluteAddr>,
) -> impl Iterator<Item = &RegionedAbsoluteAddr> {
    access.objects().into_iter().flatten()
}

/// Whether `inst` may raise a fatal comb-capture assertion: one that does,
/// or a call whose callee may, as one making comb-capture records may.
#[cfg(feature = "host-runtime")]
pub(crate) fn may_raise_fatal_capture(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    match inst {
        SIRInstruction::CombCaptureEvent {
            fatal_error_code, ..
        } => fatal_error_code.is_some(),
        SIRInstruction::Call { .. } => {
            let host = inst.host_effects();
            host.runtime_events && host.capture_flags
        }
        _ => false,
    }
}

fn remove_capture_store_aliases<'a>(
    units: impl IntoIterator<Item = &'a ExecutionUnit<RegionedAbsoluteAddr>>,
    aliases: &mut crate::HashMap<AbsoluteAddr, AbsoluteAddr>,
) {
    for eu in units {
        for block in eu.blocks.values() {
            let mut last_store = None;
            for inst in &block.instructions {
                match inst {
                    SIRInstruction::Store(addr, _, _, _, _, comb_capture_sites) => {
                        let abs = addr.absolute_addr();
                        if !comb_capture_sites.is_empty() {
                            aliases.remove(&abs);
                        }
                        last_store = Some(abs);
                    }
                    SIRInstruction::CombCaptureEnableIfChanged { sites, .. } => {
                        if !sites.is_empty()
                            && let Some(addr) = last_store
                        {
                            aliases.remove(&addr);
                        }
                        last_store = None;
                    }
                    _ => {
                        last_store = None;
                    }
                }
            }
        }
    }
}

pub(crate) mod verify {
    pub(crate) use celox_sir::verify::*;
}

pub use celox_frontend_core::TraceSimModule as SimModule;
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) use celox_runtime::SignalArrayLayout;
pub use celox_runtime::{SignalRef, SignalSlot};

/// The objects that `units` access in the working region, through the
/// functions they call too.
fn working_region_addrs<'u>(
    units: impl Iterator<Item = &'u ExecutionUnit<RegionedAbsoluteAddr>>,
) -> crate::HashSet<AbsoluteAddr> {
    let mut addrs = crate::HashSet::default();
    for eu in units {
        for block in eu.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    // A function can use the working region on behalf of an
                    // FF.
                    SIRInstruction::Call { effects, .. } => addrs.extend(
                        effects
                            .reads
                            .iter()
                            .chain(&effects.writes)
                            .filter(|addr| addr.region == WORKING_REGION)
                            .map(|addr| addr.absolute_addr()),
                    ),
                    SIRInstruction::Load(_, addr, _, _)
                    | SIRInstruction::Store(addr, _, _, _, _, _)
                        if addr.region == WORKING_REGION =>
                    {
                        addrs.insert(addr.absolute_addr());
                    }
                    SIRInstruction::Commit(src, dst, _, _, _) => {
                        if src.region == WORKING_REGION {
                            addrs.insert(src.absolute_addr());
                        }
                        if dst.region == WORKING_REGION {
                            addrs.insert(dst.absolute_addr());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    addrs
}

/// Keep the stable and working copies of an FF bank in the same relative
/// order and alignment. A stable-only clock or sparse array inserted in a
/// bank changes the distance between the two copies for every later word.
/// Leave the access order within each group and the final shared-bank
/// ordering intact.
fn rank_working_pairs(rank: &mut HashMap<AbsoluteAddr, u32>, working: &HashSet<AbsoluteAddr>) {
    if working.is_empty() {
        return;
    }
    let count = u32::try_from(rank.len()).unwrap_or(u32::MAX);
    for (addr, slot) in rank {
        if !working.contains(addr) {
            *slot = slot.saturating_add(count);
        }
    }
}

#[cfg(test)]
mod working_region_tests {
    use super::*;

    #[test]
    fn working_pairs_stay_together_in_access_order() {
        let objects = [5, 2, 1, 3, 0, 4].map(|id| AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: celox_design::StateObjectId(id),
        });
        let mut rank = objects.iter().copied().zip(0u32..).collect();
        let paired = [objects[1], objects[3], objects[4]];
        rank_working_pairs(&mut rank, &HashSet::from_iter(paired));
        let mut ordered = objects;
        ordered.sort_by_key(|id| rank[id]);
        assert_eq!(ordered[..3], paired);
        assert_eq!(ordered[3..], [objects[0], objects[2], objects[5]]);
    }

    #[test]
    fn allocates_working_objects_read_directly_or_written_by_called_functions() {
        let object = AbsoluteAddr {
            instance_id: InstanceId(0),
            var_id: celox_design::StateObjectId(4),
        };
        let working = RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, object);
        let read_only = RegionedAbsoluteAddr::from_absolute_addr(
            WORKING_REGION,
            AbsoluteAddr {
                var_id: celox_design::StateObjectId(6),
                ..object
            },
        );
        let stable = RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            AbsoluteAddr {
                var_id: celox_design::StateObjectId(5),
                ..object
            },
        );
        let unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: [(
                BlockId(0),
                crate::ir::BasicBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instructions: vec![
                        SIRInstruction::Load(RegisterId(0), read_only, SIROffset::Static(0), 32),
                        SIRInstruction::Call {
                            function: celox_sir::FunctionId(0),
                            frame: RegisterId(0),
                            args: Vec::new(),
                            outputs: Vec::new(),
                            dst: None,
                            effects: std::sync::Arc::new(celox_sir::CallEffects {
                                reads: vec![stable],
                                writes: vec![working],
                                ..Default::default()
                            }),
                        },
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: Default::default(),
        };
        assert_eq!(
            working_region_addrs(std::iter::once(&unit)),
            [object, read_only.absolute_addr()].into_iter().collect()
        );
    }
}

#[cfg(test)]
mod tests;
