use std::{collections::BTreeSet, fmt};

use celox_design::{
    DomainKind, InitialStateValue, PortTypeKind, RegionedVarAddrBase, RuntimeErrorInfo,
    RuntimeEventSite, TriggerSet, VarAtomBase, VariableMetadata,
};
use celox_sir::{BasicBlock, ExecutionUnit};
use celox_slt::{CombObserver, FfAccessSummary, LogicPath, NodeId, SLTNodeArena, SymbolicStore};
use veryl_analyzer::ir::{VarId, VarPath, Variable};
use veryl_analyzer::symbol::Affiliation;
use veryl_metadata::{ClockType, ResetType};
use veryl_parser::resource_table::StrId;

use crate::{
    BuildConfig, HashMap, ParserError, SourceVarId, VariableKind,
    lowering::{bitaccess, latch::lower_retained_comb_process, types::resolve_total_width},
};

type RegionedVarAddr = RegionedVarAddrBase<VarId>;
#[derive(Clone, Debug)]
pub struct PortRef {
    pub operand: VarId,
    pub name: StrId,
    pub index: usize,
    pub variable: VarId,
    pub width: usize,
    pub signed: bool,
}

/// Veryl-owned sidecar retained only until source identities and testbench AST
/// nodes have been projected into the source-neutral symbolic core.
pub struct VerylSymbolicRtl<'a> {
    pub symbolic: crate::symbolic::artifact::SymbolicRtl,
    pub module_ir: HashMap<celox_design::ModuleId, &'a veryl_analyzer::ir::Module>,
    pub source_id_maps: HashMap<celox_design::ModuleId, HashMap<VarId, SourceVarId>>,
    pub inferred_latch_diagnostics: Vec<crate::FrontendDiagnostic>,
}

/// Whether a Veryl module can supply a declaration and port layout to SV.
/// A value generic can leave a width unresolved even on a known type
/// such as `logic<W>`. Its concrete instances link through the Veryl IR.
pub fn has_concrete_signature(module: &veryl_analyzer::ir::Module) -> bool {
    let signature = &module.signature;
    if let Some(symbol) = veryl_analyzer::symbol_table::get_rc(signature.symbol)
        && symbol.generic_parameters().iter().any(|(name, param)| {
            param.default_value.is_none()
                && !signature
                    .generic_parameters
                    .iter()
                    .any(|(bound, _)| bound == name)
        })
    {
        return false;
    }
    // A default such as `Pkg::N` may resolve only on an instance. Check
    // both the declaration types and every variable projected for the body.
    module
        .port_types
        .values()
        .map(|(ty, _)| ty)
        .chain(module.variables.values().map(|variable| &variable.r#type))
        .all(|ty| !ty.is_unknown() && ty.total_bits().is_some())
}

/// Export source-neutral port signatures before either language's hierarchy is
/// linked. The bodies stay in the Veryl IR and are lowered by this frontend.
pub fn external_signatures(
    ir: &veryl_analyzer::ir::Ir,
    config: &BuildConfig,
) -> Result<crate::symbolic::artifact::ExternalHierarchy, ParserError> {
    external_signatures_named(ir, config, |module| module.name.to_string())
}

/// Like [`external_signatures`], but registers each module under `name`, so
/// modules that share a source name stay distinct.
pub fn external_signatures_named(
    ir: &veryl_analyzer::ir::Ir,
    config: &BuildConfig,
    name: impl Fn(&veryl_analyzer::ir::Module) -> String,
) -> Result<crate::symbolic::artifact::ExternalHierarchy, ParserError> {
    use crate::symbolic::artifact::{ExternalHierarchy, ExternalModule};
    use veryl_analyzer::ir::Component;

    // Veryl children link through the IR, but the SV modules beneath them
    // still have to be prepared by the SV frontend. Instances of one analyzed
    // body share it, so each body is visited once across all exported roots.
    // Bodies are keyed by address: equal signatures can still differ in the
    // aliases of their SV children.
    type Memo = HashMap<*const veryl_analyzer::ir::Module, std::rc::Rc<Vec<StrId>>>;
    fn sv_descendants(module: &veryl_analyzer::ir::Module, memo: &mut Memo) -> Vec<StrId> {
        let mut names = Vec::new();
        let mut seen = crate::HashSet::default();
        for declaration in &module.declarations {
            let veryl_analyzer::ir::Declaration::Inst(instance) = declaration else {
                continue;
            };
            match instance.component.as_ref() {
                Component::SystemVerilog(child) => {
                    if seen.insert(child.name) {
                        names.push(child.name);
                    }
                }
                Component::Module(child) => {
                    let key: *const _ = child;
                    let nested = match memo.get(&key) {
                        Some(nested) => nested.clone(),
                        None => {
                            let nested = std::rc::Rc::new(sv_descendants(child, memo));
                            memo.insert(key, nested.clone());
                            nested
                        }
                    };
                    names.extend(nested.iter().filter(|&&name| seen.insert(name)));
                }
                Component::Interface(_) => {}
            }
        }
        names
    }
    let mut memo = Memo::default();

    let mut external = ExternalHierarchy::default();
    for component in &ir.components {
        let Component::Module(module) = component else {
            continue;
        };
        if !has_concrete_signature(module) {
            continue;
        }
        let empty = VerylSimModule {
            name: module.name,
            variables: module.variables.clone(),
            ff_access_summaries: HashMap::default(),
            event_graphs: HashMap::default(),
            event_bodies: HashMap::default(),
            parallel_ff_parts: HashMap::default(),
            instances: Default::default(),
            port_refs: Vec::new(),
            indexed_instance_names: crate::HashSet::default(),
            comb_blocks: Vec::new(),
            comb_process_ranges: Vec::new(),
            comb_observers: Vec::new(),
            runtime_errors: HashMap::default(),
            runtime_event_sites: Vec::new(),
            memory_file_bases: Vec::new(),
            initial_memory_values: Vec::new(),
            comb_boundaries: HashMap::default(),
            arena: SLTNodeArena::new(),
            store: SymbolicStore::default(),
            reset_clock_map: HashMap::default(),
        };
        let ids = project_id_map(module)?;
        let mut port_ids = module.ports.values().copied().collect::<Vec<_>>();
        port_ids.sort();
        let port_order = port_ids.iter().map(|id| ids[id]).collect();
        let (mut sim_module, _, _) =
            project_module_with_ids(&empty, module, config, ids, &HashMap::default())?;
        sim_module.name = name(module);
        let unresolved_instances = sv_descendants(module, &mut memo)
            .into_iter()
            .map(|name| veryl_parser::resource_table::get_str_value(name).unwrap_or_default())
            .collect();
        let id = celox_design::ModuleId(external.modules.len());
        external.roots.insert(sim_module.name.clone(), id);
        external.modules.insert(
            id,
            ExternalModule {
                sim_module,
                port_order,
                unresolved_instances,
            },
        );
    }
    Ok(external)
}

/// One authored combinational process, before source identity projection.
#[derive(Clone)]
pub struct CombProcess {
    pub paths: std::ops::Range<usize>,
    pub reads: crate::HashSet<VarAtomBase<VarId>>,
    pub token: veryl_parser::token_range::TokenRange,
    /// Exact bounded specialization proved that every output is independent
    /// of values stored by the process's preceding activation.
    pub proven_combinational: bool,
    /// Binary selector coverage alone does not remove X/Z retention. With
    /// `proven_combinational` also set, two-state lowering completed it.
    pub proven_binary_combinational: bool,
}

#[derive(Clone)]
pub struct VerylSimModule {
    pub name: StrId,
    pub variables: HashMap<VarId, Variable>,
    pub ff_access_summaries: HashMap<TriggerSet<VarId>, FfAccessSummary<RegionedVarAddr>>,
    pub event_graphs: HashMap<TriggerSet<VarId>, celox_slt::next_state::NextStateForm<VarId>>,
    pub event_bodies: HashMap<
        TriggerSet<VarId>,
        celox_frontend_core::symbolic::artifact::EventBody<RegionedVarAddr>,
    >,
    /// Independently evaluated parts of each FF trigger group, lowered only
    /// for lane-partitioned builds.
    pub parallel_ff_parts:
        HashMap<TriggerSet<VarId>, Vec<crate::symbolic::artifact::FfPart<RegionedVarAddr>>>,
    pub instances: HashMap<StrId, Vec<celox_design::ModuleId>>,
    pub port_refs: Vec<PortRef>,
    /// Source instance declarations that explicitly have an array dimension.
    pub indexed_instance_names: crate::HashSet<StrId>,
    pub comb_blocks: Vec<LogicPath<VarId>>,
    /// Output projections belonging to each authored combinational process.
    pub comb_process_ranges: Vec<CombProcess>,
    pub comb_observers: Vec<CombObserver<VarId>>,
    pub runtime_errors: HashMap<i64, RuntimeErrorInfo<VarId>>,
    pub runtime_event_sites: Vec<RuntimeEventSite>,
    /// The directories the memory file loads of the units look relative
    /// names up in.
    pub memory_file_bases: Vec<celox_design::MemoryFileBase>,
    pub initial_memory_values: Vec<InitialStateValue<VarId>>,
    pub comb_boundaries: HashMap<VarId, BTreeSet<usize>>,
    pub arena: SLTNodeArena<VarId>,
    pub store: SymbolicStore<VarId, NodeId>,
    /// Maps reset VarId to clock VarId, derived from FF declarations.
    pub reset_clock_map: HashMap<VarId, VarId>,
}

impl fmt::Debug for VerylSimModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimModule")
            .field("name", &self.name)
            .field("variables", &"<omitted>")
            .field("ff_access_summaries", &self.ff_access_summaries)
            .field("event_bodies", &self.event_bodies)
            .field("instances", &self.instances)
            .field("indexed_instance_names", &self.indexed_instance_names)
            .field("comb_blocks", &self.comb_blocks)
            .field("comb_boundaries", &self.comb_boundaries)
            .field("arena", &self.arena)
            .field("store", &self.store)
            .field("reset_clock_map", &self.reset_clock_map)
            .finish()
    }
}

impl VerylSimModule {
    pub fn find_var_id(&self, path: &VarPath) -> VarId {
        self.variables
            .iter()
            .find(|(_, variable)| &variable.path == path)
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("Variable '{path}' not found in module"))
    }
}

fn variable_kind(kind: veryl_analyzer::ir::VarKind) -> VariableKind {
    use veryl_analyzer::ir::VarKind;
    match kind {
        VarKind::Param => VariableKind::Parameter,
        VarKind::Const => VariableKind::Constant,
        VarKind::Input => VariableKind::Input,
        VarKind::Output => VariableKind::Output,
        VarKind::Inout => VariableKind::Inout,
        VarKind::Variable => VariableKind::Variable,
        VarKind::Let => VariableKind::Let,
    }
}

fn port_kind(kind: &veryl_analyzer::ir::TypeKind, config: &BuildConfig) -> PortTypeKind {
    use veryl_analyzer::ir::TypeKind;
    match kind {
        TypeKind::Clock | TypeKind::ClockPosedge | TypeKind::ClockNegedge => PortTypeKind::Clock,
        TypeKind::Reset => match config.reset_type {
            ResetType::AsyncHigh => PortTypeKind::ResetAsyncHigh,
            ResetType::AsyncLow => PortTypeKind::ResetAsyncLow,
            ResetType::SyncHigh => PortTypeKind::ResetSyncHigh,
            ResetType::SyncLow => PortTypeKind::ResetSyncLow,
        },
        TypeKind::ResetAsyncHigh => PortTypeKind::ResetAsyncHigh,
        TypeKind::ResetAsyncLow => PortTypeKind::ResetAsyncLow,
        TypeKind::ResetSyncHigh => PortTypeKind::ResetSyncHigh,
        TypeKind::ResetSyncLow => PortTypeKind::ResetSyncLow,
        TypeKind::Logic => PortTypeKind::Logic,
        TypeKind::Bit => PortTypeKind::Bit,
        _ => PortTypeKind::Other,
    }
}

fn domain_kind(kind: &veryl_analyzer::ir::TypeKind, config: &BuildConfig) -> DomainKind {
    use veryl_analyzer::ir::TypeKind;
    match kind {
        TypeKind::Clock => match config.clock_type {
            ClockType::PosEdge => DomainKind::ClockPosedge,
            ClockType::NegEdge => DomainKind::ClockNegedge,
        },
        TypeKind::ClockPosedge => DomainKind::ClockPosedge,
        TypeKind::ClockNegedge => DomainKind::ClockNegedge,
        TypeKind::Reset => match config.reset_type {
            ResetType::AsyncHigh => DomainKind::ResetAsyncHigh,
            ResetType::AsyncLow => DomainKind::ResetAsyncLow,
            ResetType::SyncHigh | ResetType::SyncLow => DomainKind::Other,
        },
        TypeKind::ResetAsyncHigh => DomainKind::ResetAsyncHigh,
        TypeKind::ResetAsyncLow => DomainKind::ResetAsyncLow,
        _ => DomainKind::Other,
    }
}

fn is_4state(kind: &veryl_analyzer::ir::TypeKind) -> bool {
    use veryl_analyzer::ir::TypeKind;
    match kind {
        TypeKind::Clock
        | TypeKind::ClockPosedge
        | TypeKind::ClockNegedge
        | TypeKind::Reset
        | TypeKind::ResetAsyncHigh
        | TypeKind::ResetAsyncLow
        | TypeKind::ResetSyncHigh
        | TypeKind::ResetSyncLow
        | TypeKind::Logic => true,
        TypeKind::Struct(value) => value
            .members
            .iter()
            .any(|member| is_4state(&member.r#type.kind)),
        TypeKind::Union(value) => value
            .members
            .iter()
            .any(|member| is_4state(&member.r#type.kind)),
        TypeKind::Enum(value) => is_4state(&value.r#type.kind),
        _ => false,
    }
}

fn map_trigger(
    trigger: &TriggerSet<VarId>,
    ids: &HashMap<VarId, SourceVarId>,
) -> TriggerSet<SourceVarId> {
    TriggerSet {
        clock: ids[&trigger.clock],
        resets: trigger.resets.iter().map(|id| ids[id]).collect(),
    }
}

fn map_regioned(
    address: &RegionedVarAddr,
    ids: &HashMap<VarId, SourceVarId>,
) -> crate::symbolic::artifact::SymbolicRegionedAddr {
    crate::symbolic::artifact::SymbolicRegionedAddr {
        region: address.region,
        var_id: ids[&address.var_id],
    }
}

fn map_execution_unit(
    unit: &ExecutionUnit<RegionedVarAddr>,
    ids: &HashMap<VarId, SourceVarId>,
) -> ExecutionUnit<crate::symbolic::artifact::SymbolicRegionedAddr> {
    ExecutionUnit {
        entry_block_id: unit.entry_block_id,
        blocks: unit
            .blocks
            .iter()
            .map(|(&id, block)| {
                (
                    id,
                    BasicBlock {
                        id: block.id,
                        params: block.params.clone(),
                        instructions: block
                            .instructions
                            .iter()
                            .map(|instruction| instruction.map_addr(|addr| map_regioned(addr, ids)))
                            .collect(),
                        terminator: block.terminator.clone(),
                    },
                )
            })
            .collect(),
        register_map: unit.register_map.clone(),
    }
}

fn map_observer(
    observer: &CombObserver<VarId>,
    source_arena: &SLTNodeArena<VarId>,
    target_arena: &mut SLTNodeArena<SourceVarId>,
    cache: &mut HashMap<NodeId, NodeId>,
    ids: &HashMap<VarId, SourceVarId>,
) -> Result<CombObserver<SourceVarId>, celox_slt::SLTNodeFactsError> {
    let map_id = |id: &VarId| ids[id];
    let mut map_node = |node| {
        source_arena
            .get(node)
            .map_addr(node, source_arena, target_arena, cache, &map_id)
    };
    let map_atoms = |atoms: &[VarAtomBase<VarId>]| {
        atoms
            .iter()
            .map(|atom| VarAtomBase::new(ids[&atom.id], atom.access.lsb, atom.access.msb))
            .collect()
    };
    Ok(CombObserver {
        site_id: observer.site_id,
        activation_group: observer.activation_group,
        guard: observer.guard.map(&mut map_node).transpose()?,
        args: observer
            .args
            .iter()
            .copied()
            .map(&mut map_node)
            .collect::<Result<_, _>>()?,
        loop_runner: observer.loop_runner.map(&mut map_node).transpose()?,
        sensitivity: map_atoms(&observer.sensitivity),
        sensitivity_counters: observer
            .sensitivity_counters
            .iter()
            .map(|(atom, counter)| {
                (
                    VarAtomBase::new(ids[&atom.id], atom.access.lsb, atom.access.msb),
                    ids[counter],
                )
            })
            .collect(),
        local_inputs: observer
            .local_inputs
            .iter()
            .map(|(id, node)| Ok((ids[id], map_node(*node)?)))
            .collect::<Result<_, celox_slt::SLTNodeFactsError>>()?,
        observed_inputs: map_atoms(&observer.observed_inputs),
        position_inputs: map_atoms(&observer.position_inputs),
        preceding_writes: map_atoms(&observer.preceding_writes),
        written_before: map_atoms(&observer.written_before),
        written_input_atoms: map_atoms(&observer.written_input_atoms),
        written_inputs: observer.written_inputs.iter().map(|id| ids[id]).collect(),
        captured_in_loop: observer.captured_in_loop,
    })
}

/// Project analyzer-owned variable identities into the neutral symbolic domain.
pub(crate) fn project_id_map(
    ir: &veryl_analyzer::ir::Module,
) -> Result<HashMap<VarId, SourceVarId>, ParserError> {
    let mut source_variables = ir.variables.keys().copied().collect::<Vec<_>>();
    source_variables.sort_unstable();
    source_variables
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let source_id = SourceVarId(u32::try_from(index).map_err(|_| {
                ParserError::illegal_context(
                    "frontend source identity projection",
                    "module has more than u32::MAX variables",
                    None,
                )
            })?);
            Ok((id, source_id))
        })
        .collect()
}

/// Reflect one declaration for both the interpreter and symbolic lowering.
pub(crate) fn project_variable(
    ir: &veryl_analyzer::ir::Module,
    id: VarId,
    variable: &Variable,
    source_id: SourceVarId,
    config: &BuildConfig,
) -> Result<crate::VariableInfo, ParserError> {
    let (dimensions, _, _) = bitaccess::get_dimensions_and_strides(ir, id)?;
    let packed_dims = dimensions
        .into_iter()
        .skip(variable.r#type.array.iter().count())
        .collect();
    Ok(crate::VariableInfo {
        id: source_id,
        path: variable
            .path
            .0
            .iter()
            .map(|part| veryl_parser::resource_table::get_str_value(*part).unwrap_or_default())
            .collect(),
        var_kind: variable_kind(variable.kind),
        signed: variable.r#type.signed,
        metadata: VariableMetadata {
            width: resolve_total_width(ir, variable)?,
            is_4state: is_4state(&variable.r#type.kind),
            kind: domain_kind(&variable.r#type.kind, config),
            type_kind: port_kind(&variable.r#type.kind, config),
            array_dims: variable
                .r#type
                .array
                .iter()
                .filter_map(|value| *value)
                .collect(),
            value_kind: if variable.r#type.is_string() {
                celox_design::ValueKind::StrRef
            } else {
                celox_design::ValueKind::Bits
            },
        },
        packed_ranges: Vec::new(),
        packed_dims,
        unpacked_ranges: Vec::new(),
    })
}

pub(crate) fn project_module_with_ids(
    module: &VerylSimModule,
    ir: &veryl_analyzer::ir::Module,
    config: &BuildConfig,
    ids: HashMap<VarId, SourceVarId>,
    child_ids: &HashMap<celox_design::ModuleId, HashMap<VarId, SourceVarId>>,
) -> Result<
    (
        crate::symbolic::artifact::SimModule,
        HashMap<VarId, SourceVarId>,
        Vec<crate::FrontendDiagnostic>,
    ),
    ParserError,
> {
    let mut source_variables = ir.variables.iter().collect::<Vec<_>>();
    source_variables.sort_unstable_by_key(|(id, _)| **id);

    let mut source_texts = HashMap::default();
    let mut variables = source_variables
        .into_iter()
        .map(|(id, variable)| {
            let info = project_variable(ir, *id, variable, ids[id], config)?;
            Ok((
                info.id,
                crate::symbolic::artifact::SymbolicVariable {
                    path: info.path,
                    kind: info.var_kind,
                    signed: info.signed,
                    metadata: info.metadata,
                    packed_ranges: info.packed_ranges,
                    packed_dims: info.packed_dims,
                    unpacked_ranges: info.unpacked_ranges,
                    source: Some(celox_frontend_core::SourceLocation {
                        path: variable.token.beg.source.to_string(),
                        text: source_texts
                            .entry(variable.token.beg.source)
                            .or_insert_with(|| {
                                std::sync::Arc::<str>::from(variable.token.beg.source.get_text())
                            })
                            .clone(),
                        span: (&variable.token).into(),
                    }),
                    module_affiliated: variable.affiliation == Affiliation::Module,
                },
            ))
        })
        .collect::<Result<HashMap<_, _>, ParserError>>()?;

    let mut arena = SLTNodeArena::new();
    let mut cache = HashMap::default();
    let mut instance_ports = crate::symbolic::artifact::InstancePorts::default();
    let mut operands = HashMap::default();
    for port in &module.port_refs {
        let name = veryl_parser::resource_table::get_str_value(port.name).unwrap_or_default();
        let child = module.instances[&port.name][port.index];
        let child_id = child_ids.get(&child).unwrap_or(&ids)[&port.variable];
        operands.insert(
            port.operand,
            instance_ports.bind(&name, port.index, child_id),
        );
    }
    let map_id = |id: &VarId| operands.get(id).copied().unwrap_or_else(|| ids[id]);
    let mut comb_blocks: Vec<_> = module
        .comb_blocks
        .iter()
        .map(|path| path.map_addr(&module.arena, &mut arena, &mut cache, &map_id))
        .collect::<Result<_, _>>()?;
    let mut inferred_latch_diagnostics = Vec::new();
    if config.allow_inferred_latches {
        for process in &module.comb_process_ranges {
            if process.proven_combinational && process.proven_binary_combinational {
                // Two-state lowering completed the process's binary cases:
                // only absorb the analyzer's coverage warning for them.
                inferred_latch_diagnostics.push(crate::FrontendDiagnostic::inferred_latch(
                    &process.token,
                    true,
                ));
            } else if !process.proven_combinational
                && lower_retained_comb_process(
                    &mut comb_blocks[process.paths.clone()],
                    &arena,
                    &mut variables,
                    process
                        .reads
                        .iter()
                        .map(|atom| {
                            VarAtomBase::new(ids[&atom.id], atom.access.lsb, atom.access.msb)
                        })
                        .collect(),
                )
            {
                inferred_latch_diagnostics.push(crate::FrontendDiagnostic::inferred_latch(
                    &process.token,
                    false,
                ));
            }
        }
    }
    let comb_observers = module
        .comb_observers
        .iter()
        .map(|observer| map_observer(observer, &module.arena, &mut arena, &mut cache, &ids))
        .collect::<Result<_, _>>()?;

    let mut next_state = crate::symbolic::artifact::NextStateForms::default();
    for (trigger, form) in &module.event_graphs {
        let form = form.map(map_id, |node| {
            module
                .arena
                .get(node)
                .map_addr(node, &module.arena, &mut arena, &mut cache, &map_id)
        })?;
        next_state.evaluations.insert(
            map_trigger(trigger, &ids),
            vec![crate::symbolic::artifact::EdgeEvaluation::Graph(form)],
        );
    }
    Ok((
        crate::symbolic::artifact::SimModule {
            testbench_variables: Default::default(),
            time_precision: None,
            time_scale: celox_design::TimeScale::default(),
            name: veryl_parser::resource_table::get_str_value(module.name).unwrap_or_default(),
            variables,
            ff_access_summaries: module
                .ff_access_summaries
                .iter()
                .map(|(trigger, summary)| {
                    (
                        map_trigger(trigger, &ids),
                        FfAccessSummary {
                            reads: summary
                                .reads
                                .iter()
                                .map(|atom| {
                                    VarAtomBase::new(
                                        map_regioned(&atom.id, &ids),
                                        atom.access.lsb,
                                        atom.access.msb,
                                    )
                                })
                                .collect(),
                            writes: summary
                                .writes
                                .iter()
                                .map(|atom| {
                                    VarAtomBase::new(
                                        map_regioned(&atom.id, &ids),
                                        atom.access.lsb,
                                        atom.access.msb,
                                    )
                                })
                                .collect(),
                            dynamic_writes: summary
                                .dynamic_writes
                                .iter()
                                .map(|address| map_regioned(address, &ids))
                                .collect(),
                        },
                    )
                })
                .collect(),
            event_bodies: module
                .event_bodies
                .iter()
                .map(|(trigger, body)| {
                    (
                        map_trigger(trigger, &ids),
                        celox_frontend_core::symbolic::artifact::EventBody {
                            sample: body
                                .sample
                                .as_ref()
                                .map(|unit| map_execution_unit(unit, &ids)),
                            publish: map_execution_unit(&body.publish, &ids),
                        },
                    )
                })
                .collect(),
            split_commit_ff_blocks: HashMap::default(),
            parallel_ff_parts: module
                .parallel_ff_parts
                .iter()
                .map(|(trigger, parts)| {
                    (
                        map_trigger(trigger, &ids),
                        parts
                            .iter()
                            .map(|part| part.map_units(|unit| map_execution_unit(unit, &ids)))
                            .collect(),
                    )
                })
                .collect(),
            // The hierarchy builder declares children from the analyzer's
            // ordered instance sequence after projecting each module.
            instances: HashMap::default(),
            instance_ports,
            indexed_instance_names: module
                .indexed_instance_names
                .iter()
                .map(|name| veryl_parser::resource_table::get_str_value(*name).unwrap_or_default())
                .collect(),
            instance_index_bases: Default::default(),
            comb_blocks,
            comb_observers,
            runtime_errors: module
                .runtime_errors
                .iter()
                .map(|(&code, info)| {
                    (
                        code,
                        RuntimeErrorInfo {
                            message: info.message.clone(),
                            signals: info.signals.iter().map(|id| ids[id]).collect(),
                        },
                    )
                })
                .collect(),
            runtime_event_sites: module.runtime_event_sites.clone(),
            memory_file_bases: module.memory_file_bases.clone(),
            extern_functions: Vec::new(),
            folded_initial_memory_values: Vec::new(),
            declaration_initial_memory_values: module
                .initial_memory_values
                .iter()
                .filter(|value| {
                    matches!(
                        module.variables[&value.address].kind,
                        veryl_analyzer::ir::VarKind::Const | veryl_analyzer::ir::VarKind::Param
                    )
                })
                .map(|value| InitialStateValue {
                    address: ids[&value.address],
                    data: value.data.clone(),
                })
                .collect(),
            initial_memory_values: module
                .initial_memory_values
                .iter()
                .map(|value| InitialStateValue {
                    address: ids[&value.address],
                    data: value.data.clone(),
                })
                .collect(),
            comb_boundaries: module
                .comb_boundaries
                .iter()
                .map(|(id, boundaries)| (ids[id], boundaries.clone()))
                .collect(),
            arena,
            reset_clock_map: module
                .reset_clock_map
                .iter()
                .map(|(reset, clock)| (ids[reset], ids[clock]))
                .collect(),
            event_sensed_signals: Vec::new(),
            processes: Vec::new(),
            functions: Vec::new(),
            function_frames: Vec::new(),
            imported_functions: Vec::new(),
            package_bindings: HashMap::default(),
            hierarchical_bindings: HashMap::default(),
            ref_port_bindings: Vec::new(),
            staged_nba_bindings: Vec::new(),
            alias_working_bindings: Vec::new(),
            counter_slots: Vec::new(),
            pending_slots: Vec::new(),
            comb_alternatives: Vec::new(),
            wait_sites: Vec::new(),
            nba_sites: Vec::new(),
            nba_switches: Vec::new(),
            host_request_sites: Vec::new(),
            time_slot: None,
            sample_shadows: Vec::new(),
            initial_copies: Vec::new(),
            next_state,
        },
        ids,
        inferred_latch_diagnostics,
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use veryl_analyzer::{
        ir::{Type, TypeKind, TypeKindEnum},
        symbol::SymbolId,
    };

    use super::is_4state;

    fn enum_with_backing(kind: TypeKind) -> TypeKind {
        TypeKind::Enum(Arc::new(TypeKindEnum {
            id: SymbolId::default(),
            r#type: Box::new(Type::new(kind)),
        }))
    }

    #[test]
    fn enum_state_kind_follows_its_backing_type() {
        assert!(is_4state(&enum_with_backing(TypeKind::Logic)));
        assert!(!is_4state(&enum_with_backing(TypeKind::Bit)));
    }
}

#[cfg(test)]
mod source_location_tests {
    use super::*;
    use veryl_analyzer::{Analyzer, Context};
    use veryl_parser::{Parser, resource_table};

    #[test]
    fn projected_locations_share_file_contents_and_preserve_spans() {
        let code = "module Top (a: input logic, b: output logic) { assign b = a; }\n";
        let metadata = veryl_metadata::Metadata::create_default("prj").unwrap();
        let parser = Parser::parse(code, &"shared.veryl").unwrap();
        let analyzer = Analyzer::new(&metadata);
        assert!(analyzer.analyze_pass1("prj", &parser.veryl).is_empty());
        assert!(Analyzer::analyze_post_pass1().is_empty());
        let mut ir = veryl_analyzer::ir::Ir::default();
        let mut context = Context::default();
        assert!(
            analyzer
                .analyze_pass2(&parser.veryl, &mut context, Some(&mut ir))
                .is_empty()
        );
        assert!(Analyzer::analyze_post_pass2(&ir).is_empty());
        let top = resource_table::insert_str("Top");
        let rtl = crate::parse_ir(&ir, &BuildConfig::default(), &top).unwrap();
        let module = &rtl.symbolic.modules[&rtl.symbolic.root_id];
        let locations = module
            .variables
            .values()
            .filter_map(|v| v.source.as_ref())
            .collect::<Vec<_>>();
        assert!(locations.len() >= 2);
        for location in &locations {
            assert_eq!(location.text.as_ref(), code);
            assert!(std::sync::Arc::ptr_eq(&locations[0].text, &location.text));
            let cloned = (**location).clone();
            assert!(std::sync::Arc::ptr_eq(&location.text, &cloned.text));
        }
        assert!(
            locations
                .iter()
                .any(|location| location.span != locations[0].span)
        );
    }
}
