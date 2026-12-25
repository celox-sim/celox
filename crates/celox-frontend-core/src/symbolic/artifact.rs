use std::{collections::BTreeSet, fmt};

use celox_design::{
    CounterSlots, ExternFunction, InitialStateValue, ModuleId, NbaPosition, NbaSite, ProcessSlots,
    RegionedVarAddrBase, RuntimeErrorInfo, RuntimeEventSite, TriggerSet, VarAtomBase,
    VariableMetadata, WaitSite,
};
use celox_sir::ExecutionUnit;
use celox_slt::{CombObserver, FfAccessSummary, LogicPath, SLTNodeArena};

use crate::{HashMap, HashSet, SourceLocation, SourceVarId, VariableKind};

pub type SymbolicRegionedAddr = RegionedVarAddrBase<SourceVarId>;
/// A child variable referenced by a node in the enclosing module's arena.
#[derive(Clone, Debug)]
pub struct InstancePort {
    pub name: String,
    pub index: usize,
    pub variable: SourceVarId,
}

/// Module-local graph operands for child variables. References grow down from
/// the end of the ID space. Assembly checks disjointness with declared variables.
#[derive(Clone, Debug, Default)]
pub struct InstancePorts {
    ports: Vec<InstancePort>,
    // The frontend visits each child, including unconnected children, in
    // declaration order. Port operands alone cannot recover that order.
    declarations: Vec<(String, usize)>,
}

impl InstancePorts {
    pub fn bind(&mut self, name: &str, index: usize, variable: SourceVarId) -> SourceVarId {
        let slot = u32::try_from(self.ports.len()).expect("too many instance port references");
        self.ports.push(InstancePort {
            name: name.to_owned(),
            index,
            variable,
        });
        SourceVarId(!slot)
    }

    pub fn get(&self, id: SourceVarId) -> Option<&InstancePort> {
        self.ports.get((!id.0) as usize)
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = (SourceVarId, &InstancePort)> {
        self.ports
            .iter()
            .enumerate()
            .map(|(i, port)| (SourceVarId(!(i as u32)), port))
    }
}

/// Source-independent variable metadata consumed by symbolic assembly.
#[derive(Clone, Debug)]
pub struct SymbolicVariable {
    pub path: Vec<String>,
    pub kind: VariableKind,
    pub signed: bool,
    pub metadata: VariableMetadata,
    /// Declared packed bounds, most significant dimension first.
    pub packed_ranges: Vec<(i128, i128)>,
    pub packed_dims: Vec<usize>,
    /// Declared unpacked bounds, in storage order; empty uses zero-based dimensions.
    pub unpacked_ranges: Vec<(i128, i128)>,
    pub source: Option<SourceLocation>,
    pub module_affiliated: bool,
}

/// One independently evaluated part of an FF trigger group.
#[derive(Clone, Debug)]
pub struct FfPart<A> {
    /// Seeds and next-state stores of the part's targets.
    pub evaluate: ExecutionUnit<A>,
    /// Publication of the part's staged targets.
    pub apply: ExecutionUnit<A>,
}

impl<A> FfPart<A> {
    pub fn map_units<B>(&self, map: impl Fn(&ExecutionUnit<A>) -> ExecutionUnit<B>) -> FfPart<B> {
        FfPart {
            evaluate: map(&self.evaluate),
            apply: map(&self.apply),
        }
    }
}

/// One resumable process of a module, lowered to a single kernel unit.
///
/// The kernel may only access stable state. Its control slots are module
/// variables, so every instance of the module owns a separate copy.
#[derive(Clone, Debug)]
pub struct SymbolicProcess {
    pub kernel: ExecutionUnit<SymbolicRegionedAddr>,
    pub slots: ProcessSlots<SourceVarId>,
    pub frame: Option<celox_design::ProcessFrame<SourceVarId>>,
    pub origin: celox_design::ProcessOrigin,
    /// The calls at which the kernel can be suspended inside the callee,
    /// naming functions of the module (see [`celox_design::FunctionFrame`]).
    pub call_resumes: Vec<celox_design::CallResume>,
}

/// The commit of a trigger group's results, split by region.
#[derive(Clone, Debug)]
pub struct SplitCommit<A> {
    /// Commits of the results of blocking assignments.
    pub active: ExecutionUnit<A>,
    /// Commits of the results of nonblocking assignments.
    pub nba: ExecutionUnit<A>,
}

/// A combinational process that `comb_blocks` holds both as symbolic
/// definitions and as an imperative unit. The symbolic form computes only
/// the final value of each written variable; the unit performs every store,
/// so the counters of a watched variable see the intermediate values
/// (IEEE 1800-2023 4.3, 9.4.2). Assembly keeps the unit for an instance in
/// which a variable of `candidates` is counted, and the symbolic
/// definitions otherwise.
#[derive(Clone, Debug)]
pub struct CombAlternative {
    /// The `process` of the unit's paths.
    pub process: SourceVarId,
    /// Optional symbolic startup-gate `process` paired with the symbolic paths
    /// (for four-state `always @*`), dropped when the imperative alternative is kept.
    pub symbolic_gate: Option<SourceVarId>,
    /// The ranges the symbolic definitions write; other drivers may write
    /// the other bits of the same variables.
    pub targets: Vec<VarAtomBase<SourceVarId>>,
    /// The variables the unit may store twice in one execution.
    pub candidates: Vec<SourceVarId>,
}

/// Procedural entries of one source trigger. A graph supplies the missing
/// sample when its symbolic roots are available after elaboration.
#[derive(Clone, Debug)]
pub struct EventBody<A> {
    pub sample: Option<ExecutionUnit<A>>,
    pub publish: ExecutionUnit<A>,
}

impl<A> EventBody<A> {
    /// Append actions in source order within each part of the event.
    pub fn append(
        self,
        next: Self,
        merge: impl Fn(ExecutionUnit<A>, ExecutionUnit<A>) -> ExecutionUnit<A>,
    ) -> Self {
        let sample = match (self.sample, next.sample) {
            (Some(first), Some(second)) => Some(merge(first, second)),
            (first, second) => first.or(second),
        };
        Self {
            sample,
            publish: merge(self.publish, next.publish),
        }
    }
}

#[derive(Clone, Default)]
pub struct SimModule {
    /// Storage a frontend's separately compiled testbench or component can access.
    pub testbench_variables: HashSet<SourceVarId>,
    /// A frontend's global tick precision; absent for scale-free frontends.
    pub time_precision: Option<celox_design::TimePrecision>,
    /// Local unit and precision; scale-free frontends use the 1ps default.
    pub time_scale: celox_design::TimeScale,
    pub name: String,
    pub variables: HashMap<SourceVarId, SymbolicVariable>,
    pub ff_access_summaries:
        HashMap<TriggerSet<SourceVarId>, FfAccessSummary<SymbolicRegionedAddr>>,
    pub event_bodies: HashMap<TriggerSet<SourceVarId>, EventBody<SymbolicRegionedAddr>>,
    /// Publication split into the commit of the blocking results (the
    /// active region) and that of the nonblocking ones (the NBA region), for
    /// a domain whose blocking results another unit observes before the NBA
    /// region. Empty when the frontend does not distinguish them.
    pub split_commit_ff_blocks: HashMap<TriggerSet<SourceVarId>, SplitCommit<SymbolicRegionedAddr>>,
    /// Lane-partitioning alternative for a trigger group split into parts which may be
    /// evaluated concurrently. Empty unless several lanes were requested.
    pub parallel_ff_parts: HashMap<TriggerSet<SourceVarId>, Vec<FfPart<SymbolicRegionedAddr>>>,
    pub instances: HashMap<String, Vec<ModuleId>>,
    pub instance_ports: InstancePorts,
    pub indexed_instance_names: HashSet<String>,
    /// The index of the first element of an instance name, when it is not
    /// 0: the lower bound of a SystemVerilog instance array such as `u[3:2]`.
    pub instance_index_bases: HashMap<String, usize>,
    pub comb_blocks: Vec<LogicPath<SourceVarId>>,
    pub comb_observers: Vec<CombObserver<SourceVarId>>,
    pub runtime_errors: HashMap<i64, RuntimeErrorInfo<SourceVarId>>,
    pub runtime_event_sites: Vec<RuntimeEventSite>,
    /// The directories the memory file loads of the module's units look
    /// relative names up in.
    pub memory_file_bases: Vec<celox_design::MemoryFileBase>,
    /// Extern functions the module calls; its `ExternCall`s index this list.
    pub extern_functions: Vec<ExternFunction>,
    pub initial_memory_values: Vec<InitialStateValue<SourceVarId>>,
    pub folded_initial_memory_values: Vec<InitialStateValue<SourceVarId>>,
    /// Static declaration state, before initial blocks or combinational activity.
    pub declaration_initial_memory_values: Vec<InitialStateValue<SourceVarId>>,
    pub comb_boundaries: HashMap<SourceVarId, BTreeSet<usize>>,
    pub arena: SLTNodeArena<SourceVarId>,
    pub reset_clock_map: HashMap<SourceVarId, SourceVarId>,
    /// Virtual event domain handles `(handle, signal)` that sense `signal` at
    /// another edge or role without a combinational copy assignment.
    pub event_sensed_signals: Vec<(SourceVarId, SourceVarId)>,
    /// Resumable processes in declaration order.
    pub processes: Vec<SymbolicProcess>,
    /// Subroutines the frontend lowered out of line, which the module's
    /// units enter through `SIRInstruction::Call`, by the module-local
    /// `FunctionId` those calls name. Assembly places a copy of each in every
    /// instance of the module, since a function reads and writes the state
    /// of its instance. Their frame slots are addressed in the FRAME region.
    pub functions: Vec<celox_sir::FunctionUnit<SymbolicRegionedAddr>>,
    /// What the runtime reads in a saved frame of each of `functions`, in
    /// the same order.
    pub function_frames: Vec<celox_design::FunctionFrame>,
    /// Functions of other modules that the module's units call, numbered
    /// after `functions`: `FunctionId(functions.len() + k)` names function
    /// `imported_functions[k].1` of module `imported_functions[k].0`, which
    /// has exactly one instance, whose copy every instance of this module
    /// calls. The frontend imports a function only when that copy serves
    /// this module's calls as one of its own would.
    pub imported_functions: Vec<(ModuleId, u32)>,
    /// Variables of the module that denote a variable of a package (IEEE
    /// 1800-2023 26.2). Every instance of the module refers to that one
    /// object instead of a state object of its own.
    pub package_bindings: HashMap<SourceVarId, PackageBinding>,
    /// Variables of the module that denote a variable of another instance,
    /// named by a hierarchical name (IEEE 1800-2023 23.6). Each instance of
    /// the module refers to the object its binding locates from it.
    pub hierarchical_bindings: HashMap<SourceVarId, HierarchicalBinding>,
    /// Child instance `ref` ports that alias variables of this module (IEEE
    /// 1800-2023 23.3.3.2).
    pub ref_port_bindings: Vec<RefPortBinding>,
    /// Staged nonblocking `(value, mask)` shadow pairs keyed by `(process, delay, target)`,
    /// allowing assembly to merge aliased sibling `ref` stages per instance in
    /// executed statement order.
    pub staged_nba_bindings: Vec<StagedNbaBinding>,
    /// Per-process working shadows for aliased `ref` port variables; see
    /// [`AliasWorkingBinding`].
    pub alias_working_bindings: Vec<AliasWorkingBinding>,
    /// Counter objects of the signals that a unit of the module may store
    /// twice between two runtime checks (see
    /// `crate::watch::multi_store_candidates`). Assembly counts a signal's
    /// occurrences only if a flip-flop domain or a wait watches it.
    pub counter_slots: Vec<CounterSlots<SourceVarId>>,
    /// Objects that hold the occurrences of a flip-flop's repeated writes
    /// to a signal until their commit (see `crate::watch::PendingSlots`).
    /// Assembly uses them only for the signals it counts.
    pub pending_slots: Vec<crate::watch::PendingSlots<SourceVarId>>,
    /// Combinational processes lowered both ways; see [`CombAlternative`].
    pub comb_alternatives: Vec<CombAlternative>,
    /// Wait sites of the module's processes; `process` indexes
    /// [`Self::processes`].
    pub wait_sites: Vec<WaitSite<SourceVarId>>,
    /// Nonblocking sites of the module's processes; `process` indexes
    /// [`Self::processes`].
    pub nba_sites: Vec<NbaSite<SourceVarId>>,
    /// Nonblocking sites whose kernel has both a staged and a queued path.
    pub nba_switches: Vec<NbaSwitch<SourceVarId>>,
    /// Synchronous host operations of the module processes.
    pub host_request_sites: Vec<celox_design::HostRequestSite<SourceVarId>>,
    /// The variable through which the module's code reads the simulation
    /// time; see `RuntimeSchema::time_slots`.
    pub time_slot: Option<SourceVarId>,
    /// Variables and their sampled copies; see
    /// `RuntimeSchema::sample_shadows`.
    pub sample_shadows: Vec<(SourceVarId, SourceVarId)>,
    /// Variables and copies that start with their value; see
    /// `RuntimeSchema::initial_copies`.
    pub initial_copies: Vec<(SourceVarId, SourceVarId)>,
    /// The next-state forms of the module's `always_ff` processes, when
    /// the frontend lowered them so; see [`NextStateForms`].
    pub next_state: NextStateForms,
}

/// A contiguous sequence of sampled updates, or a procedure that must run
/// at this point in the active region. Graphs on either side sample separately.
#[derive(Clone, Debug)]
pub enum EdgeEvaluation<A, B> {
    Graph(celox_slt::next_state::NextStateForm<A>),
    Procedure(ExecutionUnit<B>),
}

/// The next-state forms (`celox_slt::next_state`) of the edge-triggered
/// processes a frontend lowered into one: each with its trigger set, its
/// nodes in the same `SimModule::arena` as all combinational paths.
#[derive(Clone, Debug, Default)]
pub struct NextStateForms {
    /// Executable evaluations in source order, including procedural boundaries.
    pub evaluations:
        HashMap<TriggerSet<SourceVarId>, Vec<EdgeEvaluation<SourceVarId, SymbolicRegionedAddr>>>,
    pub forms: Vec<(
        TriggerSet<SourceVarId>,
        celox_slt::next_state::NextStateForm<SourceVarId>,
    )>,
}

/// A nonblocking site whose kernel has two paths, as
/// `ProcessKernelBuilder::nonblocking_switched` builds them. The staged path
/// stages the value in the site's `value` and sets its `pending` flag; the
/// queued path leaves the value in `queued` and returns to the runtime.
/// Assembly keeps one path: the staged one only if nothing else writes the
/// site's target and nothing can observe when the target is updated. For the
/// queued path it makes `queued` the site's value and `queued_position` its
/// position, and drops the flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NbaSwitch<A> {
    /// The site's `value` object, which identifies the site.
    pub value: A,
    /// The one-bit variable whose load selects the path. It holds no state:
    /// assembly replaces the selection by a jump.
    pub switch: A,
    /// The value object of the queued path.
    pub queued: A,
    /// The position objects of the queued path, for a site with a run-time
    /// position.
    pub queued_position: Option<NbaPosition<A>>,
}

impl<A: Copy> NbaSwitch<A> {
    pub fn map<B>(&self, mut map: impl FnMut(&A) -> B) -> NbaSwitch<B> {
        NbaSwitch {
            value: map(&self.value),
            switch: map(&self.switch),
            queued: map(&self.queued),
            queued_position: self
                .queued_position
                .map(|position| position.map(|var| map(&var))),
        }
    }
}

/// The variable of another instance a module variable denotes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HierarchicalBinding {
    pub start: HierarchicalStart,
    /// The instance path segments from the start instance to the instance
    /// that holds the target, as in [`crate::InstancePath`].
    pub path: Vec<(String, usize)>,
    /// The target variable, by the module of that instance: instances of
    /// one module may reach instances of different modules.
    pub targets: Vec<(ModuleId, SourceVarId)>,
}

/// Where the instance path of a [`HierarchicalBinding`] starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HierarchicalStart {
    /// The top instance.
    Root,
    /// The ancestor that many levels above the instance holding the
    /// variable; 0 is that instance.
    Ancestor(usize),
}

/// The package variable a module variable denotes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PackageBinding {
    /// The module holding the package's variables; see
    /// [`SymbolicRtl::packages`].
    pub package: ModuleId,
    pub var_id: SourceVarId,
    /// The variable is simulator state that the design's tasks set, such
    /// as the assertion control state of `$assertoff` (IEEE 1800-2023
    /// 20.11), rather than a variable of the design: any process may write
    /// it, so its drivers are not checked.
    pub simulator_state: bool,
}

/// A child instance's `ref` port aliasing a variable of its parent module.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RefPortBinding {
    pub instance: String,
    pub index: usize,
    pub child_port: SourceVarId,
    pub parent_var: SourceVarId,
}

/// One process's staged nonblocking `(value, mask)` shadow pair for `target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StagedNbaBinding {
    pub process: usize,
    pub delay: u64,
    pub target: SourceVarId,
    pub value: SourceVarId,
    pub mask: SourceVarId,
}

/// One process's private working shadow for an aliased `ref` port variable,
/// allowing assembly to merge sibling shadows per `(instance, process)`
/// when their targets collide without disturbing other processes' `WORKING`
/// state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AliasWorkingBinding {
    pub process: usize,
    pub target: SourceVarId,
    pub shadow: SourceVarId,
}

impl SimModule {
    /// Declare a child in source order and return its hierarchy index.
    /// Keep the position within the group, so a later module-ID relocation
    /// (e.g. a mixed-language parent) updates the same child.
    pub fn declare_instance(&mut self, name: &str, child: ModuleId) -> usize {
        let group = self.instances.entry(name.to_owned()).or_default();
        let position = group.len();
        group.push(child);
        self.instance_ports
            .declarations
            .push((name.to_owned(), position));
        self.instance_index(name, position)
    }

    pub(crate) fn visit_children(&self, mut visit: impl FnMut(&str, usize, ModuleId, bool)) {
        let mut emit = |name: &str, children: &[ModuleId], position: usize| {
            let indexed = children.len() > 1 || self.indexed_instance_names.contains(name);
            visit(
                name,
                self.instance_index(name, position),
                children[position],
                indexed,
            );
        };
        if self.instance_ports.declarations.is_empty() {
            for (name, children) in &self.instances {
                for position in 0..children.len() {
                    emit(name, children, position);
                }
            }
        } else {
            for (name, position) in &self.instance_ports.declarations {
                emit(name, &self.instances[name], *position);
            }
        }
    }

    /// The hierarchy index of element `position` of instance `name`.
    pub fn instance_index(&self, name: &str, position: usize) -> usize {
        self.instance_index_bases.get(name).copied().unwrap_or(0) + position
    }

    /// The variables of the module whose stores assembly instruments one
    /// by one, because something observes each store: a wait reads them,
    /// an occurrence counter or pending-change slot watches them, a
    /// nonblocking site targets them, a combinational observer is
    /// sensitive to them, or they clock or reset a flip-flop domain or are
    /// declared as a clock or reset. Assembly instruments only the units
    /// the runtime runs, never the function units they call, so a store
    /// in a function unit into any of these would go unobserved: a
    /// frontend keeps such stores out of function units, and assembly
    /// rejects a function unit that makes one (see
    /// `schedule_symbolic_rtl_reporting_loops`).
    ///
    /// Assembly adds what only the hierarchy shows: the signals that the
    /// clock and reset ports of other instances alias.
    /// The part of [`Self::instrumented_storage`] whose stores assembly
    /// instruments in the units of processes and flip-flops only, which no
    /// function unit may store into: what flip-flops' pending counts
    /// stage. A function unit's store into the target of a nonblocking
    /// assignment makes the site queue its value, as a process kernel's
    /// store does (`staged_nba_sites`). Assembly instruments a function
    /// unit's stores for the counters of waits and event controls as a
    /// process kernel's, the occurrences of flip-flop events included, and
    /// a combinational process calls none that stores into what
    /// combinational observers capture. Whether a function unit may store
    /// into an event is assembly's to decide, as only the hierarchy shows
    /// which units call it.
    pub fn function_excluded_storage(&self) -> HashSet<SourceVarId> {
        self.pending_slots
            .iter()
            .map(|slots| slots.signal)
            .collect()
    }

    pub fn instrumented_storage(&self) -> HashSet<SourceVarId> {
        let domains = self
            .event_bodies
            .keys()
            .chain(self.split_commit_ff_blocks.keys())
            .chain(self.parallel_ff_parts.keys())
            .flat_map(|triggers| {
                std::iter::once(triggers.clock).chain(triggers.resets.iter().copied())
            });
        let declared = self.variables.iter().filter_map(|(&id, variable)| {
            matches!(
                variable.metadata.kind,
                celox_design::DomainKind::ClockPosedge
                    | celox_design::DomainKind::ClockNegedge
                    | celox_design::DomainKind::ResetAsyncHigh
                    | celox_design::DomainKind::ResetAsyncLow
            )
            .then_some(id)
        });
        self.wait_sites
            .iter()
            .flat_map(WaitSite::reads)
            .chain(self.counter_slots.iter().map(|slots| slots.signal))
            .chain(self.pending_slots.iter().map(|slots| slots.signal))
            .chain(self.nba_sites.iter().map(|site| site.target))
            .chain(
                self.comb_observers
                    .iter()
                    .flat_map(|observer| observer.sensitivity.iter().map(|atom| atom.id)),
            )
            .chain(domains)
            .chain(declared)
            .collect()
    }
}

impl fmt::Debug for SimModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimModule")
            .field("name", &self.name)
            .field("variables", &"<omitted>")
            .field("ff_access_summaries", &self.ff_access_summaries)
            .field("event_bodies", &self.event_bodies)
            .field("instances", &self.instances)
            .field("instance_ports", &self.instance_ports)
            .field("indexed_instance_names", &self.indexed_instance_names)
            .field("instance_index_bases", &self.instance_index_bases)
            .field("comb_blocks", &self.comb_blocks)
            .field("comb_boundaries", &self.comb_boundaries)
            .field("arena", &self.arena)
            .field("reset_clock_map", &self.reset_clock_map)
            .field("processes", &self.processes)
            .field("functions", &self.functions)
            .field("package_bindings", &self.package_bindings)
            .field("hierarchical_bindings", &self.hierarchical_bindings)
            .field("ref_port_bindings", &self.ref_port_bindings)
            .field("staged_nba_bindings", &self.staged_nba_bindings)
            .field("alias_working_bindings", &self.alias_working_bindings)
            .finish()
    }
}

#[derive(Clone)]
pub struct ExternalModule {
    pub sim_module: SimModule,
    pub port_order: Vec<SourceVarId>,
    pub unresolved_instances: Vec<String>,
}

#[derive(Clone, Default)]
pub struct ExternalHierarchy {
    pub modules: HashMap<ModuleId, ExternalModule>,
    pub roots: HashMap<String, ModuleId>,
    /// The modules of `modules` that hold package variables, by package
    /// name; see [`SymbolicRtl::packages`].
    pub packages: Vec<(String, ModuleId)>,
}

pub struct SymbolicRtl {
    pub modules: HashMap<ModuleId, SimModule>,
    pub module_names: HashMap<ModuleId, String>,
    pub root_id: ModuleId,
    /// The root module is one the frontend generated to instantiate several
    /// top-level modules (see [`celox_design::ElaboratedDesign::hidden_root`]).
    pub hidden_root: bool,
    /// Modules holding the variables of a package, by package name. Each is
    /// instantiated once, outside the instance hierarchy, and the
    /// [`SimModule::package_bindings`] of other modules refer to its
    /// variables.
    pub packages: Vec<(String, ModuleId)>,
    /// Initial values that differ between the instances of a module, such as
    /// the id of an interface instance for virtual interfaces.
    pub instance_values: Vec<InstanceValue>,
    /// What the homes of runtime event and host request sites denote
    /// ([`celox_design::SiteHome`]).
    pub site_homes: celox_design::SiteHomes,
}

/// The initial value of a variable of one instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceValue {
    /// The instance, as in [`crate::InstancePath`].
    pub path: Vec<(String, usize)>,
    pub variable: SourceVarId,
    pub value: num_bigint::BigUint,
}

#[derive(Clone)]
pub struct RelocationModule {
    pub comb_blocks: Vec<LogicPath<crate::SourceAddr>>,
    pub comb_observers: Vec<CombObserver<crate::SourceAddr>>,
}

impl fmt::Debug for RelocationModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelocationModule")
            .field("comb_blocks", &self.comb_blocks)
            .field("comb_observers", &self.comb_observers)
            .finish()
    }
}
