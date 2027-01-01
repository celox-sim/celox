//! SystemVerilog lowering adapter for the shared Celox frontend.
//!
//! SystemVerilog syntax and semantic analysis belongs in the
//! `celox-sv-analyzer` crate. This module converts analyzed SV into the shared
//! symbolic assembly model. It intentionally lives beside that assembly rather
//! than in the public `celox` facade or in a misleading frontend-to-frontend
//! dependency.

use std::collections::BTreeSet;
use std::path::Path;

use celox_design::{
    BinaryOp, BitAccess, DisplaySizing, DomainKind, ExternDirection, ExternFunction,
    ExternSignature, ExternType, InitialStateData, InitialStateValue, ModuleId, NbaSite,
    PROCESS_DELAY_WIDTH, PROCESS_STATUS_WIDTH, PortTypeKind, ProcessSlots, RegionedVarAddrBase,
    ReportLocation, RuntimeErrorInfo, RuntimeEventKind, RuntimeEventSite, STABLE_REGION, Severity,
    TIME_SLOT_WIDTH, TriggerSet, UnaryOp, VarAtomBase, WORKING_REGION, WaitSite,
};
use celox_frontend_core::process::PROCESS_RESUME_WIDTH;
use celox_frontend_core::symbolic::artifact::{
    CombAlternative, ExternalHierarchy, ExternalModule, NbaSwitch, PackageBinding, RefPortBinding,
    SimModule, SymbolicProcess, SymbolicRtl, SymbolicVariable,
};
use celox_frontend_core::{
    FrontendTrace, FrontendTraceOptions, LoweringPhase, ParserError, ScheduledRtlOutput,
    SourceLocation, SourceVarId, VariableKind, symbolic::width::coerce_node_width,
};
use celox_sir::{
    BlockId, ExecutionUnit, SIRBuilder, SIRInstruction, SIROffset, SIRTerminator, SIRValue,
    merge_sir_eus,
};
use celox_slt::{
    CombObserver, LogicPath, LogicPathTarget, NodeId, SLTIndex, SLTIndexKind, SLTNode, SLTNodeArena,
};
use celox_sv_analyzer as sv;
use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};
use num_bigint::BigUint;

mod case_equality;
mod comb;
mod comb_processes;
mod comb_retention;
mod dataflow;
mod direct;
mod direct_process;
mod driver_validation;
mod drivers;
mod elaboration;
mod event_inputs;
mod expr;
mod external_hierarchy;
mod ff;
mod ff_graph;
mod ff_next_state;
mod ff_processes;
mod floating;
mod hierarchical_net_drivers;
mod hierarchy;
mod initial_processes;
mod instances;
mod interconnect;
mod interfaces;
mod masked;
mod module;
mod net_resolution;
mod net_strength;
mod operators;
mod out_of_line;
mod packages;
mod procedural;
mod recursion;
mod ref_ports;
mod schedule;
mod staging;
pub use staging::{
    CallFrame, CallSlot, CallTarget, Continuation, ProcedureId, Resume, StreamKind, TierBindings,
    TieredCompilation,
};
mod select;
mod shared_variables;
mod sources;
mod specialize;
mod state_mode;
mod strength_format;
mod types;
mod virtual_interfaces;

// The entry points the crate root exports.
pub use external_hierarchy::{
    ForeignModuleResolver, prepare_external_hierarchy, prepare_external_hierarchy_preprocessed,
    prepare_external_hierarchy_with_foreign, prepare_external_hierarchy_with_foreign_resolver,
    prepare_external_hierarchy_with_foreign_resolver_and_latch_policy,
    prepare_external_hierarchy_with_foreign_resolver_with_options,
    prepare_external_hierarchy_with_foreign_resolver_with_options_and_latch_policy,
};
pub use interfaces::{
    InterfaceSignature, interface_signatures, interface_signatures_for,
    interface_signatures_for_with_options, interface_signatures_preprocessed,
};
pub use schedule::{
    DirectExternalHierarchy, DirectExternalState, DirectSvChild, ForeignDirectLowerer,
    elaborate_preprocessed_with_tiering, elaborate_sources, elaborate_sources_with_tiering,
    lower_sources, prepare_direct_external_hierarchy,
    prepare_direct_external_hierarchy_preprocessed, schedule_sources,
    schedule_sources_with_force_signals, schedule_sources_with_force_signals_and_latch_policy,
    schedule_sources_with_latch_policy, schedule_sources_with_options,
    schedule_sources_with_parameter_expressions,
    schedule_sources_with_parameter_expressions_and_latch_policy,
};

// Every submodule reaches the items of these through `use super::*`.
use comb_processes::*;
use driver_validation::*;
use drivers::*;
use elaboration::*;
use expr::*;
use ff_processes::*;
use initial_processes::*;
use instances::*;
use interconnect::*;
use interfaces::*;
use module::*;
use operators::*;
use packages::*;
use select::*;
use shared_variables::*;
use sources::*;
use specialize::*;
use state_mode::*;
use types::*;

type RegionedVarAddr = RegionedVarAddrBase<SourceVarId>;
const MAX_SV_RECURSIVE_SPECIALIZATIONS: usize = 64;
/// The name of a module's [`SimModule::time_slot`].
const TIME_SLOT: &str = "$time";

#[derive(Debug, thiserror::Error)]
pub enum FrontendError {
    #[error(transparent)]
    Analyzer(#[from] sv::AnalyzerError),
    #[error(transparent)]
    Lowering(#[from] ParserError),
}

// These names cannot be authored as unescaped SV identifiers and are hidden
// from the source-facing hierarchy. The runtime image records their addresses.
const FORCE_ENABLE: &str = "@force-enable:";
const FORCE_VALUE: &str = "@force-value:";
/// The prefix of the variables `$event[k]` that hold the value of an event
/// expression, and of their copies of process-local operands.
const EVENT_PREFIX: &str = "$event[";
/// Prefix of hidden module-level constant string literal slots initialized at
/// startup (`InitialStateData::String`). They live in stable state, not
/// process-local working scratch.
const STRING_LITERAL_PREFIX: &str = "$str_lit[";

/// The variables of a module being lowered, by name. A lookup that misses a
/// local the module does not carry, as nothing the module carries declares
/// or names it, stops with an internal error (see
/// `sv::ir::Module::pruned_local`): it found a reference the analysis did
/// not.
#[derive(Clone, Debug, Default)]
pub(crate) struct VariableNames {
    names: HashMap<String, SourceVarId>,
    module: std::sync::Arc<str>,
    pruned: std::sync::Arc<[String]>,
}

impl VariableNames {
    /// The names of the variables of `module`, none yet.
    pub(crate) fn of(module: &sv::ir::Module) -> Self {
        Self {
            names: HashMap::default(),
            module: module.name().into(),
            pruned: module.pruned_locals().clone(),
        }
    }

    pub(crate) fn get(&self, name: &str) -> Option<&SourceVarId> {
        let found = self.names.get(name);
        if found.is_none() && !self.pruned.is_empty() {
            sv::ir::check_local_carried(&self.module, &self.pruned, name);
        }
        found
    }

    pub(crate) fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

impl std::ops::Deref for VariableNames {
    type Target = HashMap<String, SourceVarId>;

    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

impl std::ops::DerefMut for VariableNames {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.names
    }
}

impl std::ops::Index<&str> for VariableNames {
    type Output = SourceVarId;

    fn index(&self, name: &str) -> &SourceVarId {
        self.get(name)
            .unwrap_or_else(|| panic!("the module has variable `{name}`"))
    }
}

impl std::ops::Index<&String> for VariableNames {
    type Output = SourceVarId;

    fn index(&self, name: &String) -> &SourceVarId {
        &self[name.as_str()]
    }
}

impl FromIterator<(String, SourceVarId)> for VariableNames {
    fn from_iter<I: IntoIterator<Item = (String, SourceVarId)>>(names: I) -> Self {
        HashMap::from_iter(names).into()
    }
}

impl<'a> IntoIterator for &'a VariableNames {
    type Item = (&'a String, &'a SourceVarId);
    type IntoIter = std::collections::hash_map::Iter<'a, String, SourceVarId>;

    fn into_iter(self) -> Self::IntoIter {
        self.names.iter()
    }
}

impl From<HashMap<String, SourceVarId>> for VariableNames {
    fn from(names: HashMap<String, SourceVarId>) -> Self {
        Self {
            names,
            ..Self::default()
        }
    }
}

#[derive(Clone)]
struct SvVariable {
    float: Option<celox_sir::FloatPrecision>,
    /// What each element holds: packed bits, or a heap handle of a string
    /// or a class object.
    value_kind: celox_design::ValueKind,
    path: Vec<String>,
    width: usize,
    signed: bool,
    is_4state: bool,
    /// Flat structure storage is selected only through analyzer-checked member windows.
    is_unpacked_struct: bool,
    embedded_strings: Option<std::sync::Arc<[usize]>>,
    /// Initial value of an unpacked union or fixed array of unions (7.3).
    union_default: Option<std::sync::Arc<sv::typecheck::IntegralLiteral>>,
    packed_ranges: Vec<(i128, i128)>,
    array_dims: Vec<usize>,
    unpacked_ranges: Vec<(i128, i128)>,
    domain_kind: DomainKind,
    kind: VariableKind,
    type_kind: PortTypeKind,
    source: Option<SourceLocation>,
    /// A procedural local or a lowering temporary: not addressable by name.
    hidden: bool,
    /// A compiler-generated force control of another variable.
    force_control: Option<ForceSlot>,
    /// The variable whose sampled value this hidden copy holds
    /// (`SimModule::sample_shadows`).
    sampled_from: Option<SourceVarId>,
    /// The variable whose past sampled values this hidden register holds;
    /// it starts with the variable's value (`SimModule::initial_copies`).
    history_of: Option<Box<staging::HistoryId>>,
    /// A variable a process's lowering made to hold a value of one
    /// activation, such as an operand kept across a suspension. In a process
    /// with a frame (`celox_design::ProcessFrame::private`) each activation
    /// has its own; every other variable is the module's.
    activation_scratch: bool,
}

/// What a force control holds (see `sv::ir::ForceRole`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ForceSlotRole {
    Enable,
    Value,
    Hold,
}

/// A force control: the enable or the forced value of `target`, or the
/// hold of a procedural force. A host
/// force (`Simulator::force`) controls reads and writes of the target; a
/// procedural one (IEEE 1800-2023 10.6.2) its writes only, as the force
/// stores the value in the target itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ForceSlot {
    pub(crate) target: SourceVarId,
    pub(crate) role: ForceSlotRole,
    pub(crate) procedural: bool,
    /// A companion in the referring instance aliases storage in the target.
    pub(crate) foreign: bool,
    /// Whether a procedural force stores its value into the target (see
    /// `sv::ir::ForceControl::stored`).
    pub(crate) stored: bool,
}

impl SvVariable {
    fn default_bits(&self, four_state: bool) -> (BigUint, BigUint) {
        if let Some(initial) = &self.union_default {
            return if four_state {
                (initial.value.clone(), initial.mask.clone())
            } else {
                (
                    &initial.value ^ (&initial.value & &initial.mask),
                    BigUint::default(),
                )
            };
        }
        if four_state && self.is_4state {
            let mask = (BigUint::from(1u8) << self.width) - 1u8;
            (mask.clone(), mask)
        } else {
            (BigUint::default(), BigUint::default())
        }
    }

    fn to_symbolic_variable(&self) -> SymbolicVariable {
        SymbolicVariable {
            path: self.path.clone(),
            kind: self.kind,
            signed: self.signed,
            metadata: celox_design::VariableMetadata {
                width: self.width,
                is_4state: self.is_4state,
                kind: self.domain_kind,
                type_kind: self.type_kind,
                array_dims: self.array_dims.clone(),
                value_kind: self.value_kind,
            },
            unpacked_ranges: self.unpacked_ranges.clone(),
            packed_ranges: self.packed_ranges.clone(),
            packed_dims: self
                .packed_ranges
                .iter()
                .map(|(left, right)| left.abs_diff(*right) as usize + 1)
                .collect(),
            source: self.source.clone(),
            module_affiliated: !self.hidden,
        }
    }

    /// A hidden variable other than the time slot, whose value the lowered
    /// code computes. The time slot and the sampled copies are state the
    /// scheduler writes, `$past` histories are state their process keeps,
    /// and an event expression's variables are state its process and its
    /// continuous assignment share.
    fn is_scratch(&self) -> bool {
        self.hidden
            && self.path != [TIME_SLOT]
            && self.force_control.is_none()
            && self.sampled_from.is_none()
            && self.history_of.is_none()
            && !self.path[0].starts_with(EVENT_PREFIX)
            && !self.path[0].starts_with(STRING_LITERAL_PREFIX)
    }
}

#[derive(Clone)]
pub(crate) struct LoweredSvModule {
    kernels: Vec<staging::KernelOrigin>,
    edge_streams: Vec<(sv::ir::ProcessId, staging::Streams)>,
    edge_schedule: ff_graph::EdgeSchedule,
    source: std::sync::Arc<sv::ir::Module>,
    implicit_nets_allowed: bool,
    pub sim_module: SimModule,
    variables: HashMap<SourceVarId, SvVariable>,
    pub port_order: Vec<SourceVarId>,
    pub signal_names: VariableNames,
    constants: HashMap<String, i128>,
    parameter_types: HashMap<String, (usize, bool)>,
    pub instances: Vec<LoweredSvInstance>,
    /// Variables that denote a package variable, with its package and name.
    package_variables: Vec<(SourceVarId, String, String)>,
    /// The hidden `(copy, signal)` event copies of [`FfEventVars`].
    event_copies: Vec<(SourceVarId, SourceVarId)>,
    /// The continuous assignments of the event expressions the processes
    /// wait on, by their hidden target `$event[k]`.
    event_assignments: Vec<(SourceVarId, Vec<sv::ir::Stmt>)>,
    /// The write streams one flip-flop evaluation may write twice.
    repeated_ff_writes: Vec<FfWriteStream>,
    /// The `inout` ports whose net has its driver in this module or below it,
    /// filled in by [`resolve_inout_drivers`].
    inout_driven_inside: HashSet<String>,
    /// The generic interconnect nets and ports of the module (IEEE
    /// 1800-2023 6.6.8), by name.
    interconnect_names: HashSet<String>,
    /// The net resolution each interconnect name merged to, filled in by
    /// [`interconnect::resolve_interconnects`] (23.3.3.7.1).
    interconnect_resolutions: HashMap<String, sv::ast::NetResolution>,
    /// The merged resolution of each distinctly typed element of an
    /// interconnect array, by element index.
    interconnect_element_resolutions: HashMap<String, HashMap<usize, sv::ast::NetResolution>>,
    /// The calls the lowering inlined, when the recursion report is written.
    calls: Option<recursion::CallGraph>,
    /// The function sites of the units the module's kernels call, which
    /// each kernel that calls one lists after its own.
    unit_sites: procedural::FunctionSites,
}

#[derive(Clone)]
struct AnalyzedSvModule {
    name: String,
    interface_member_paths: HashMap<String, sv::InterfaceMemberPath>,
    // Discovery and specialization share the syntax of a compilation
    // unit. Direct lowering can release it once all analyses are final.
    source: Option<std::sync::Arc<sv::ParsedSource>>,
    implicit_nets_allowed: bool,
    /// The positional interface of every module in all sources, used to bind
    /// positional port and parameter connections.
    interfaces: std::sync::Arc<sv::ModuleInterfaces>,
    /// The packages declared in all sources, analyzed once.
    packages: std::sync::Arc<sv::Packages>,
}

impl AnalyzedSvModule {
    fn parsed(&self) -> &sv::ParsedSource {
        self.source
            .as_deref()
            .expect("syntax retained until every specialization is analyzed")
    }
}

#[derive(Clone)]
pub(crate) struct LoweredSvInstance {
    pub module_name: String,
    pub instance_name: String,
    pub unnamed_scope_len: usize,
    pub force_signals: Vec<String>,
    pub defparams: Vec<LoweredDefparam>,
    pub parameter_overrides: Vec<LoweredSvParameterOverride>,
    pub enclosing: Option<std::sync::Arc<sv::ast::EnclosingScope>>,
    /// The merged types of the child's interconnect ports as this
    /// instance connects them (IEEE 1800-2023 23.3.3.7.1), filled in
    /// by [`interconnect::resolve_interconnects`] when instances of one
    /// specialization merge them differently.
    pub interconnect_descriptor: Vec<(String, String)>,
    /// Separate callers that see different upward bindings (23.6, 23.8).
    pub upward_variant: Option<ModuleId>,
    pub port_connections: Vec<LoweredSvPortConnection>,
    /// For an element of an instance array: its position in declaration order
    /// and the number of elements.
    pub array_element: Option<(usize, usize)>,
    /// The declared element index, independent of port slice order.
    pub array_index: Option<i128>,
    /// See [`sv::ir::Instance::interface_actuals`].
    pub interface_actuals: Vec<(String, String)>,
    /// See [`sv::ir::Instance::interface_array_actuals`].
    pub interface_array_actuals: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LoweredDefparam {
    target: sv::ast::DefparamTarget,
    value: LoweredSvParameterOverride,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LoweredSvParameterOverride {
    pub name: String,
    pub value: Option<sv::ir::ConstExpr>,
    /// The data type resolved in the instantiating scope.
    pub bound_type: Option<sv::ast::Type>,
    pub bound_pattern: Option<sv::ast::BoundPattern>,
}

#[derive(Clone)]
pub(crate) struct LoweredSvPortConnection {
    pub formal: String,
    pub actual: String,
    pub actual_expr: Option<sv::ir::Expr>,
    pub implicit: bool,
    pub bound_pattern: Option<sv::ast::BoundPattern>,
    pub union_actual: Option<sv::ir::UnionPortType>,
    pub record_array: Option<sv::ir::RecordArrayPortType>,
    pub array_operand: Option<sv::ir::ArrayAssignmentOperand>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LoweredSvModuleKey {
    pub name: String,
    pub force_signals: Vec<String>,
    pub defparams: Vec<LoweredDefparam>,
    pub parameter_overrides: Vec<LoweredSvParameterOverride>,
    pub enclosing: Option<std::sync::Arc<sv::ast::EnclosingScope>>,
    /// See [`LoweredSvInstance::interconnect_descriptor`].
    pub interconnect_descriptor: Vec<(String, String)>,
    /// Separate callers that see different upward bindings (23.6, 23.8).
    pub upward_variant: Option<ModuleId>,
}

impl LoweredSvModuleKey {
    pub fn base(name: String) -> Self {
        Self {
            name,
            force_signals: Vec::new(),
            defparams: Vec::new(),
            parameter_overrides: Vec::new(),
            enclosing: None,
            interconnect_descriptor: Vec::new(),
            upward_variant: None,
        }
    }

    pub fn instance_key(instance: &LoweredSvInstance) -> Self {
        let mut parameter_overrides = instance.parameter_overrides.clone();
        parameter_overrides.sort_by(|left, right| left.name.cmp(&right.name));
        Self {
            name: instance.module_name.clone(),
            force_signals: instance.force_signals.clone(),
            defparams: instance.defparams.clone(),
            parameter_overrides,
            enclosing: instance.enclosing.clone(),
            interconnect_descriptor: instance.interconnect_descriptor.clone(),
            upward_variant: instance.upward_variant,
        }
    }
}

fn append_error_warnings<T>(
    result: &Result<T, FrontendError>,
    warnings: &mut Vec<crate::warning::PendingWarning>,
) {
    if let Err(FrontendError::Analyzer(error)) = result {
        warnings.extend(crate::warning::analyzer_warnings(error.warnings()));
    }
}

/// A numeric override retains its integral type across frontend boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SvParameterValue {
    pub bits: u128,
    pub width: usize,
    pub signed: bool,
}

impl SvParameterValue {
    fn expression(self) -> sv::ir::ConstExpr {
        sv::ir::ConstExpr::Literal(format!(
            "{}'{}h{:x}",
            self.width.max(1),
            if self.signed { "s" } else { "" },
            self.bits
        ))
    }

    fn from_expression(expr: &sv::ir::ConstExpr) -> Option<Self> {
        let literal = sv::typecheck::eval_const_integral_literal_with_types(
            expr,
            &HashMap::default(),
            &HashMap::default(),
        )?;
        if literal.width > 128 || literal.mask != BigUint::default() {
            return None;
        }
        let digits = literal.value.to_u64_digits();
        let bits = u128::from(digits.first().copied().unwrap_or(0))
            | (u128::from(digits.get(1).copied().unwrap_or(0)) << 64);
        Some(Self {
            bits,
            width: literal.width,
            signed: literal.signed,
        })
    }
}

#[derive(Clone, Debug)]
pub struct SvModuleRequest {
    pub alias: String,
    pub module: String,
    pub parameters: Vec<(String, SvParameterValue)>,
    pub interfaces: Vec<(String, String)>,
}

/// How `always @*` blocks that write a common variable run.
#[derive(Clone, Copy)]
struct SharedAlways<'a> {
    /// A running module owns its source IDs. Its native continuations start
    /// from exactly this table and append their private slots.
    continuation: Option<&'a staging::Published>,
    /// Make a variable a temporary of each block when that is unobservable
    /// within the module (the `shared_always_temporary` compatibility opt-in; see
    /// [`share_always_variables`]).
    temporaries: bool,
    /// The module's signals that hierarchical names in other modules denote.
    foreign_references: &'a HashSet<String>,
    /// An independent event control in the design may observe consecutive
    /// writes through an instance connection or a hierarchical reference.
    event_inputs: event_inputs::Shared<'a>,
    /// No module or package of the design can construct a covergroup, so
    /// the design has no covergroup instance and `$get_coverage` is 100
    /// (IEEE 1800-2023 19.11). False when the lowering does not know the
    /// whole design, which then asks the heap.
    no_covergroups: bool,
    /// No subroutine or mailbox receive in the design can bind a live
    /// element cell. Keep refreshes when lowering a partial design.
    no_element_references: bool,
}

impl Default for SharedAlways<'_> {
    fn default() -> Self {
        static EMPTY: std::sync::LazyLock<HashSet<String>> =
            std::sync::LazyLock::new(HashSet::default);
        Self {
            continuation: None,
            temporaries: false,
            foreign_references: &EMPTY,
            event_inputs: event_inputs::Shared::Local,
            no_covergroups: false,
            no_element_references: false,
        }
    }
}

/// What hierarchical names (IEEE 1800-2023 23.6) contribute to the
/// lowering of a specialization.
#[derive(Clone, Copy)]
struct HierarchicalNames<'a> {
    /// The signals of other instances that the module's names denote.
    signals: &'a [sv::ast::HierarchicalSignal],
    /// The module's signals that names in other modules write.
    foreign_writes: &'a HashMap<String, hierarchy::ForeignWrites>,
    /// The module's variables and nets that `force` statements of other
    /// modules force through hierarchical names (IEEE 1800-2023 10.6.2).
    forced: &'a [String],
    /// Access to variables imported from other instances.
    access: sv::ast::HierarchicalAccess<'a>,
    /// How `always @*` blocks that write a common variable run.
    shared: SharedAlways<'a>,
    /// Variables that multiple `ref` ports of this specialization alias within
    /// the same instance, whose non-continuous combinational and edge processes
    /// must run imperatively so sibling-port writes share storage cleanly.
    same_instance_aliased: &'a HashSet<String>,
    /// Groups of `ref` port names within the same specialization that alias
    /// the same parent variable in at least one instance.
    same_instance_alias_groups: &'a [Vec<String>],
    /// The analysis of the module with `signals`, if it is done already.
    analyzed: Option<&'a sv::Ir>,
    /// Where to append the module's recursive call cycles, if anywhere.
    recursion_report: Option<&'a std::path::Path>,
    /// Whether to lower each subroutine that can be out of line (see
    /// `AnalysisOptions::force_out_of_line_calls`).
    force_out_of_line: bool,
    /// Whether the module is the root, whose units the state modules of the
    /// packages may call (see `out_of_line::Home`).
    home: bool,
    /// What the module's `always_ff` processes are lowered to besides their
    /// units.
    next_state: NextStateOptions<'a>,
    /// The keys of the class properties that level waits of the design
    /// read, whose stores the module counts (see `ff::property_changes`).
    /// A wait that reads any other property is rejected.
    properties: &'a BTreeSet<u32>,
    /// Whether the design calls `$timeformat`, whose format every module
    /// shares (see `ff::TIME_FORMAT`).
    time_format: bool,
    /// The instances of the design, or a lowering that only discovers the
    /// hierarchy (see [`Instances`]).
    instances: Instances<'a>,
}

/// The next-state forms of `always_ff` processes a lowering makes beside
/// their units (see `ff_next_state`).
#[derive(Clone, Copy, Default)]
struct NextStateOptions<'a> {
    /// Where to append the report of the forms, if anywhere
    /// (`AnalysisOptions::ff_next_state_report`).
    report: Option<&'a std::path::Path>,
    /// Whether the forms go into the lowered module
    /// (`AnalysisOptions::ff_next_state`).
    forms: bool,
}

/// What a lowering knows of the instances of the design.
#[derive(Clone, Copy)]
enum Instances<'a> {
    /// It only discovers the hierarchy, before the properties it watches
    /// are known: the module counts the stores of the properties its own
    /// waits read, and the result is not simulated.
    Discovery,
    /// The instances of the elaborated design, which the module's virtual
    /// interface accesses and the overrides that the module classes of the
    /// design export are repeated for (see `sv::ir::Module::expand_instances`).
    Known(&'a sv::ir::InstanceExpansion<'a>),
}

impl<'a> HierarchicalNames<'a> {
    /// A lowering that only discovers the hierarchy.
    fn discovery() -> Self {
        Self::with_instances(Instances::Discovery)
    }

    /// A lowering of the design whose instances and exported overrides
    /// `expansion` holds, without hierarchical names.
    fn lowering(expansion: &'a sv::ir::InstanceExpansion<'a>) -> Self {
        Self::with_instances(Instances::Known(expansion))
    }

    fn with_instances(instances: Instances<'a>) -> Self {
        static EMPTY: std::sync::LazyLock<HashMap<String, hierarchy::ForeignWrites>> =
            std::sync::LazyLock::new(HashMap::default);
        static NO_ALIASED: std::sync::LazyLock<HashSet<String>> =
            std::sync::LazyLock::new(HashSet::default);
        static NO_PROPERTIES: BTreeSet<u32> = BTreeSet::new();
        Self {
            signals: &[],
            foreign_writes: &EMPTY,
            forced: &[],
            access: sv::ast::HierarchicalAccess::default(),
            shared: SharedAlways::default(),
            same_instance_aliased: &NO_ALIASED,
            same_instance_alias_groups: &[],
            analyzed: None,
            recursion_report: None,
            force_out_of_line: false,
            home: false,
            next_state: NextStateOptions::default(),
            properties: &NO_PROPERTIES,
            time_format: false,
            instances,
        }
    }
}

/// Which `always @(list)` processes are lowered like `always @*`.
#[derive(Clone, Copy)]
enum LevelLists<'a> {
    /// All of them stay processes.
    Processes,
    /// Every one whose list is its implicit event expression, except the
    /// demoted ones, by creation order, which take part in a combinational
    /// loop as `always @*`.
    Lowered { demoted: &'a HashSet<usize> },
}

fn next_var_id(next_id: &mut SourceVarId) -> SourceVarId {
    let id = *next_id;
    next_id.0 += 1;
    id
}

pub(crate) fn sv_top_not_found(name: String) -> ParserError {
    ParserError::TopNotFound { name }
}

pub(crate) fn unsupported_sv_instance(name: String) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "systemverilog module instantiation",
        format!("name: \"{}\"", name),
        None,
    )
}

pub(crate) fn unsupported_sv_inout(path: String) -> ParserError {
    ParserError::unsupported(
        sv::SV_FRONTEND_TRACKING_ISSUE,
        LoweringPhase::SimulatorParser,
        "systemverilog inout port",
        path,
        None,
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod interface_reflection_tests;
