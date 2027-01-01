//! State and helpers shared by the procedural lowerings.
//!
//! `always_comb` and continuous assignments are executed symbolically into
//! SLT (`comb`); `always_ff` bodies become imperative SIR (`ff`). Both lower
//! the statement IR of the analyzer, inline subroutine calls, and treat
//! procedural locals as hidden module variables.

mod calls;
mod checkpoint;
mod effects;
mod expr_types;
mod hidden;
mod loops;
mod memory_files;
pub(super) mod recursion;
mod sensitivity;
mod slt;
mod system_tasks;
mod writes;

use super::*;
use num_traits::{ToPrimitive, Zero};
use std::sync::Arc;

pub(super) use calls::*;
pub(super) use expr_types::*;
pub(super) use hidden::*;
pub(super) use loops::*;
pub(super) use memory_files::*;
pub(super) use slt::*;
pub(super) use system_tasks::*;
pub(super) use writes::*;

/// The analyzer binds each watched block to an internal counter. Aliases
/// created for cross-instance calls keep its final path component.
pub(super) fn block_counter(arg: &sv::ir::Expr) -> Option<(&str, u64)> {
    let sv::ir::Expr::Ident(name) = arg else {
        return None;
    };
    let id = name
        .rsplit_once("disable%")?
        .1
        .strip_suffix("%epoch")?
        .parse()
        .ok()?;
    Some((name, id))
}

/// A block operand identifies the counter's storage, irrespective of
/// the current generation. Only boundary markers use a value argument.
pub(super) fn block_argument<A>(
    id: A,
    block: u64,
    index: usize,
    descriptors: &mut Vec<String>,
) -> celox_design::HostRequestValue<A> {
    descriptors.resize(index, String::new());
    descriptors.push(block.to_string());
    celox_design::HostRequestValue {
        id,
        width: 64,
        signed: false,
        is_string: false,
        value_kind: celox_design::ValueKind::Bits,
        float_precision: None,
    }
}

pub(super) struct DisableEpoch {
    pub counter: Option<String>,
}

/// A suspended activation of a block can be interrupted by a disable
/// in another call of the same task or by a caller of an exported task.
/// The latter has a notification and an immediate exit at the disable
/// site, and watches the same block at each timing control in the task.
pub(super) fn disable_epoch(id: u64, body: &[sv::ir::Stmt], in_task: bool) -> Option<DisableEpoch> {
    use celox_design::ProcessOp;
    use sv::ir::{Callee, Expr, Stmt, SystemFunction};
    // The analyzer sets the high bit for declarations in subroutines.
    // These may also be targeted directly from a process body.
    if !in_task && id >> 63 == 0 {
        return None;
    }
    let mut disabled = false;
    let mut counter = None;
    for stmt in body {
        stmt.walk(&mut |s| match s {
            Stmt::DisableBlock(target) if *target == id => disabled = true,
            Stmt::Eval(Expr::Call {
                callee: Callee::System(SystemFunction::Process(ProcessOp::WatchBlock | ProcessOp::DisableBlock)),
                args, ..
            }) => {
                // Several lexical blocks may share one timing control.
                // Match only the IDs registered by the analyzer.
                for arg in args.iter().flatten() {
                    if let Some((name, watched)) = block_counter(arg) && watched == id {
                        disabled = true;
                        counter.get_or_insert_with(|| name.to_owned());
                    } else if matches!(arg, Expr::Literal(value)
                        if value.strip_prefix("64'd").and_then(|v| v.parse::<u64>().ok()) == Some(id)) {
                        disabled = true;
                    }
                }
            }
            _ => {}
        });
    }
    disabled.then_some(DisableEpoch { counter })
}

/// Select an exact case of integral literals before allocating either
/// actions or kernel slots. Both lowerings then visit the same suspension
/// points, including when the chosen item contains a timing control.
pub(super) fn literal_case<'a>(
    kind: sv::ir::CaseKind,
    selector: &sv::ir::Expr,
    items: &'a [sv::ir::CaseItem],
    default: Option<&'a [sv::ir::Stmt]>,
) -> Option<&'a [sv::ir::Stmt]> {
    use sv::ir::{CaseKind, CaseLabel, Expr};
    if kind != CaseKind::Exact {
        return None;
    }
    // IEEE 1800-2023 12.5: even labels following the first match
    // contribute to the common width and signedness.
    let shape = |expr: &Expr| {
        let Expr::Literal(text) = expr else {
            return None;
        };
        if unbased_fill_literal(text).is_some() {
            Some((1, false))
        } else {
            sv::typecheck::integral_literal_type_metadata(text)
        }
    };
    let (mut width, mut signed) = shape(selector)?;
    for label in items.iter().flat_map(|item| &item.labels) {
        let CaseLabel::Value(value) = label else {
            return None;
        };
        let (w, s) = shape(value)?;
        width = width.max(w);
        signed &= s;
    }

    let eval =
        |expr: &Expr| sv::typecheck::eval_integral_in_context(&expr.to_const()?, width, signed);
    let selected = eval(selector)?;
    for item in items {
        for label in &item.labels {
            let CaseLabel::Value(value) = label else {
                return None;
            };
            let label = eval(value)?;
            if selected.value == label.value && selected.mask == label.mask {
                return Some(&item.body);
            }
        }
    }
    Some(default.unwrap_or_default())
}

/// An exact case has no unmatched path when constant labels cover
/// every (value, mask) pair of the selector. Require the comparison
/// width for each literal so extension cannot merge distinct labels.
pub(super) fn covers_four_state_domain(items: &[sv::ir::CaseItem], width: usize) -> bool {
    let Some(count) = u32::try_from(width)
        .ok()
        .and_then(|n| 4usize.checked_pow(n))
    else {
        return false;
    };
    if width == 0 || count > items.iter().map(|item| item.labels.len()).sum::<usize>() {
        return false;
    }
    let mut labels = HashSet::default();
    for label in items.iter().flat_map(|item| &item.labels) {
        let sv::ir::CaseLabel::Value(value @ sv::ir::Expr::Literal(text)) = label else {
            return false;
        };
        if unbased_fill_literal(text).is_none()
            && sv::typecheck::integral_literal_type_metadata(text).is_none_or(|(w, _)| w != width)
        {
            return false;
        }
        let Some(literal) = value
            .to_const()
            .and_then(|expr| sv::typecheck::eval_integral_in_context(&expr, width, false))
        else {
            return false;
        };
        labels.insert((literal.value, literal.mask));
    }
    labels.len() == count
}

/// Upper bound on the iterations unrolled for one process, matching the
/// generate-loop bound of the analyzer.
pub(super) const MAX_UNROLLED_ITERATIONS: usize = 10_000;
/// Upper bound on nested subroutine inlining.
pub(super) const MAX_CALL_DEPTH: usize = 64;

pub(super) fn unsupported(construct: impl Into<String>) -> sv::AnalyzerError {
    sv::AnalyzerError::Unsupported(construct.into())
}

/// Declared addressing and element constraints of a fixed unpacked memory.
struct FixedMemory<'a> {
    bounds: Vec<(i128, i128)>,
    enumeration: Option<&'a sv::ast::Type>,
    structure: Option<&'a sv::ast::Type>,
}

/// A DPI slice keeps the element layout of its source, but a slice of a
/// bounded queue is not itself subject to that bound (7.6, 7.10.1).
#[derive(Clone, Copy)]
pub(super) enum DpiSequence<'a> {
    Declared {
        ty: &'a sv::ast::Type,
        slice: bool,
    },
    /// A computed input has no source declaration to recover after hoisting.
    Computed {
        width: usize,
        four_state: bool,
    },
}

/// The variables and subroutines of the module being lowered.
pub(super) struct ProcModule<'a> {
    pub variables: &'a mut HashMap<SourceVarId, SvVariable>,
    /// The variable each name denotes. Rebind a name through
    /// [`Self::bind_name`], which keeps the storage index up to date.
    pub name_to_id: &'a mut VariableNames,
    /// The storage of the subroutines by variable (see
    /// [`Self::is_static_storage`]), once a query asks for it.
    pub(super) storage: Option<out_of_line::StorageIndex>,
    pub next_id: SourceVarId,
    pub constants: &'a HashMap<String, i128>,
    pub parameter_types: &'a HashMap<String, (usize, bool)>,
    pub subroutines: Arc<Subroutines>,
    /// Variables that may drive an independent event control from another
    /// process, including ports and signals visible across instance boundaries.
    pub(super) armed_inputs: Arc<HashSet<String>>,
    /// The names the subroutines write (see [`super::WrittenNames`]).
    pub(super) written_names: Arc<super::WrittenNames>,
    pub(super) instance_aliases: &'a sv::ir::InstanceAliases,
    pub constant_functions: sv::RuntimeConstantFunctions<'a>,
    /// DPI-C imports of the module, by SystemVerilog name.
    pub dpi_imports: HashMap<String, sv::ir::DpiImport>,
    /// The extern functions the module calls.
    pub externs: Externs,
    pub four_state: bool,
    /// The design is known to construct no covergroup, so `$get_coverage`
    /// is 100 without asking the heap (IEEE 1800-2023 19.11).
    pub no_covergroups: bool,
    pub no_element_references: bool,
    /// The module is a program (IEEE 1800-2023 24.3): its kernels honour
    /// `$exit` (24.7).
    pub program: bool,
    pub forceable: HashMap<SourceVarId, (SourceVarId, SourceVarId)>,
    /// The hold of each procedurally forced target that procedures of the
    /// settle assign (see `sv::ir::ForceRole::Hold`).
    pub force_holds: HashMap<SourceVarId, SourceVarId>,
    /// The targets of `forceable` a procedural force controls (see
    /// [`super::ForceSlot`]): their reads are not redirected.
    pub procedurally_forced: HashSet<SourceVarId>,
    /// Hidden variables created while lowering, for the caller to publish.
    pub created: Vec<SourceVarId>,
    /// Initial string-literal handle bindings created while lowering.
    pub initial_strings: Vec<InitialStateValue<SourceVarId>>,
    /// Constant string literals deduplicated into module-level handle slots.
    string_literals: HashMap<Vec<u8>, (SourceVarId, String)>,
    temp_counter: usize,
    capture_counter: u64,
    /// What the module reports at run time.
    pub runtime: RuntimeReports,
    /// The instance whose scope `%m` names in the sites the statement being
    /// lowered makes, when it is in a copy of another instance's
    /// subroutine (`sv::ir::Stmt::SystemTask::home`, `FormatOptions::home`).
    pub site_home: Option<celox_design::SiteHome>,
    /// The sites of the module's function units.
    pub function_sites: FunctionSites,
    /// Each declaration and its shared change counter, in allocation
    /// order for checkpoint rollback. All specializations of a function
    /// use the same counter for the same declaration (`Ff::box_changes`).
    pub box_changes: Vec<(SourceVarId, SourceVarId)>,
    /// The continuous assignments `$event[k] = expr` of the event
    /// expressions the module's processes wait on, by target.
    pub event_assignments: Vec<(SourceVarId, Vec<sv::ir::Stmt>)>,
    pub(super) queue_events: HashSet<SourceVarId>,
    /// Declared class handles, distinguished from the heap objects
    /// that implement value types such as queues.
    class_handles: HashSet<SourceVarId>,
    /// Declared element layout for empty arrays and wide packed values.
    pub(super) dpi_sequence_layouts: HashMap<SourceVarId, DpiSequence<'a>>,
    pub(super) dpi_properties: HashMap<sv::ir::ObjectField, &'a sv::ast::Type>,
    /// Published clocking inputs, including interface ports and members.
    clocking_inputs: HashMap<SourceVarId, sv::ir::ClockingInputSkew>,
    fixed_memories: HashMap<SourceVarId, FixedMemory<'a>>,
    /// Where the warnings found while lowering go. A process lowered more
    /// than once repeats its warnings; the frontend reports each once.
    warnings: &'a mut Vec<crate::warning::PendingWarning>,
    /// Where the calls that the lowering inlines are recorded, for the
    /// recursion report (see [`super::recursion`]).
    pub calls: Option<&'a mut super::recursion::CallGraph>,
    /// Whether a call as an argument can suspend for a host request
    /// or to publish a write, by subroutine name.
    suspending_subroutines: HashMap<String, bool>,
    /// Rebindings in the current call chain, innermost last. Restore
    /// the original declaration before lowering a new unit. An inlined
    /// automatic owns a copy. A reference borrows another declaration's
    /// storage, so the actual itself must never be treated as a copy.
    pub(super) activation_bindings: Vec<(String, SourceVarId, Option<SourceVarId>)>,
}

/// The extern functions the module calls.
#[derive(Default)]
pub(super) struct Externs {
    /// Extern functions the module calls, by local index.
    pub functions: Vec<ExternFunction>,
    /// Number of extern calls lowered so far.
    pub calls: usize,
}

/// What the module reports at run time.
#[derive(Default)]
pub(super) struct RuntimeReports {
    /// Runtime event sites (`$display`, assertions, ...) of the module, by
    /// local site number.
    pub event_sites: Vec<RuntimeEventSite>,
    /// Runtime errors (fatal assertions) of the module, by local code.
    pub errors: HashMap<i64, RuntimeErrorInfo<SourceVarId>>,
    /// Repeated guards with the same diagnostic and no signal payload
    /// can share a local error code.
    guard_codes: HashMap<String, i64>,
}

/// The sites of the module's function units.
#[derive(Debug, Default, Clone)]
pub(super) struct FunctionSites {
    /// The host request sites of the module's function units, which every
    /// process of the module lists after its own (see
    /// [`celox_design::SiteProcess`]), numbered per family.
    pub host_request: Vec<celox_design::HostRequestSite<SourceVarId>>,
    /// The wait sites of the module's function units, which every process
    /// that can suspend inside a call lists after its own; a unit suspends
    /// with the number of the site among these, which the kernel's call
    /// turns into one among its process's sites.
    pub wait: Vec<celox_design::WaitSite<SourceVarId>>,
    /// The nonblocking assignment sites of the module's function units,
    /// listed and numbered as [`Self::wait`] are.
    pub nba: Vec<celox_design::NbaSite<SourceVarId>>,
    /// The runtime event site of the flush points of the units' waits
    /// (IEEE 1800-2023 16.4.2), made at the first.
    pub flush: Option<u32>,
}

/// Position in one specialized module, shared by both ways of lowering
/// calls. This is independent of the function cache and its storage slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SubroutineId(usize);

impl SubroutineId {
    pub fn resolve(self, module: &sv::ir::Module) -> &sv::ir::Subroutine {
        &module.subroutines()[self.0]
    }
}

pub(super) fn declarations(
    module: &sv::ir::Module,
) -> impl Iterator<Item = (SubroutineId, &Arc<sv::ir::Subroutine>)> {
    module
        .subroutines()
        .iter()
        .enumerate()
        .map(|(i, sub)| (SubroutineId(i), sub))
}

/// Recursive subroutines and timed tasks needing their own frame.
/// The call graph includes edges through default arguments.
pub(super) fn call_frames(
    module: &sv::ir::Module,
    calls: Vec<Vec<SubroutineId>>,
    timed: &HashSet<SubroutineId>,
) -> (HashSet<SubroutineId>, HashSet<SubroutineId>) {
    let graph = calls
        .into_iter()
        .map(|callees| callees.into_iter().map(|id| id.0).collect())
        .collect::<Vec<_>>();
    let recursive: HashSet<_> = super::recursion::recursive_components(&graph)
        .into_iter()
        .flatten()
        .map(SubroutineId)
        .collect();
    // A timed function or recursive caller has a resumable body. Bind
    // nested automatic tasks once instead of embedding every descendant
    // at every call site in that body's persistent frame. The same
    // declaration can also be reached directly from a process.
    let mut pending: Vec<_> = timed
        .iter()
        .copied()
        .filter(|id| recursive.contains(id) || !id.resolve(module).is_task)
        .collect();
    let mut framed = HashSet::default();
    while let Some(parent) = pending.pop() {
        if framed.insert(parent) {
            pending.extend(
                graph[parent.0]
                    .iter()
                    .copied()
                    .map(SubroutineId)
                    .filter(|id| timed.contains(id)),
            );
        }
    }
    // Bindings through a reference may need an invocation-specific
    // capture. Keep these tasks with the caller that owns the address.
    framed.retain(|&id| {
        let sub = id.resolve(module);
        sub.is_task && sub.automatic && !sub.params.iter().any(|p| p.direction.is_reference())
    });
    (recursive, framed)
}

/// The subroutines of a module by name. A lookup that misses one the module
/// does not carry, as its processes and initializers reach none of them,
/// stops with an internal error (see `sv::ir::Module::pruned`): it found a
/// call the analysis did not, and inlining or skipping it would change what
/// the call does.
pub(super) struct Subroutines {
    module: String,
    by_name: HashMap<String, (SubroutineId, Arc<sv::ir::Subroutine>)>,
    pruned: Arc<[String]>,
}

impl Subroutines {
    pub fn of(module: &sv::ir::Module) -> Self {
        Self {
            module: module.name().to_string(),
            by_name: declarations(module)
                .map(|(id, sub)| (sub.name.clone(), (id, sub.clone())))
                .collect(),
            pruned: module.pruned_subroutines().clone(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&Arc<sv::ir::Subroutine>> {
        self.resolve(name).map(|(_, sub)| sub)
    }

    pub fn get_key_value(&self, name: &str) -> Option<(&String, &Arc<sv::ir::Subroutine>)> {
        self.resolve(name).map(|(_, sub)| (&sub.name, sub))
    }

    pub fn resolve(&self, name: &str) -> Option<(SubroutineId, &Arc<sv::ir::Subroutine>)> {
        let found = self.by_name.get(name);
        if found.is_none() {
            sv::ir::check_carried(&self.module, &self.pruned, name);
        }
        found.map(|(id, sub)| (*id, sub))
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.by_name.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &Arc<sv::ir::Subroutine>> {
        self.by_name.values().map(|(_, sub)| sub)
    }
}

impl std::ops::Index<&str> for Subroutines {
    type Output = Arc<sv::ir::Subroutine>;

    fn index(&self, name: &str) -> &Self::Output {
        self.get(name)
            .unwrap_or_else(|| panic!("the module has subroutine `{name}`"))
    }
}

/// What every lowering of a module reads of its subroutines, made once for
/// the module: its subroutines by name, and the functions a lowering may
/// evaluate.
pub(super) struct ModuleTables {
    armed_inputs: Arc<HashSet<String>>,
    subroutines: Arc<Subroutines>,
    written_names: Arc<super::WrittenNames>,
    constant_functions: sv::RuntimeConstantTable,
    /// See [`ProcModule::no_covergroups`].
    no_covergroups: bool,
    no_element_references: bool,
}

impl ModuleTables {
    /// The variables whose writes must be visible to an independent
    /// event control or an expression with automatic operands (9.4).
    pub(super) fn event_roots(module: &sv::ir::Module) -> HashSet<String> {
        let mut properties = HashSet::default();
        let mut inputs = Self::event_sources(module, &mut properties);
        inputs.extend(properties);
        inputs
    }

    pub(super) fn event_sources(
        module: &sv::ir::Module,
        properties: &mut HashSet<String>,
    ) -> HashSet<String> {
        let mut armed_inputs = HashSet::default();
        let mut callees = None;
        let mut observe = |items: &[sv::ir::EventItem], independent: bool| {
            if !independent && items.iter().all(|item| item.iff.is_none()) {
                return;
            }
            let callees = callees.get_or_insert_with(|| Subroutines::of(module));
            let subroutine = |name: &str| callees.get(name).map(Arc::as_ref);
            // For an event or gate that reads a property, the waiter
            // samples its own receiver and condition. Publish changes to
            // all their operands before the next blocking assignment.
            let mut property = false;
            for item in items {
                for expr in std::iter::once(&item.expr).chain(&item.iff) {
                    for op in super::ff::heap_reads(subroutine, expr) {
                        if let sv::ir::ObjectOp::Load(field) = op
                            && let sv::ir::ChangeKey::Property(key) = field.key
                        {
                            properties.insert(super::ff::property_changes(key));
                            property = true;
                        }
                    }
                }
            }
            if independent || property {
                for item in items {
                    super::ff::collect_level_reads(&item.expr, &mut armed_inputs, subroutine);
                    if property && let Some(iff) = &item.iff {
                        super::ff::collect_level_reads(iff, &mut armed_inputs, subroutine);
                    }
                }
            }
        };
        let mut locals = None;
        for stmt in module
            .initial_processes()
            .iter()
            .flat_map(|p| p.body())
            .chain(module.ff_processes().iter().flat_map(|p| p.body()))
            .chain(module.comb_processes().iter().flat_map(|p| p.body()))
            .chain(module.subroutines().iter().flat_map(|sub| &sub.body))
        {
            stmt.walk(&mut |stmt| {
                if let sv::ir::Stmt::WaitEvent(items) = stmt {
                    // A wait on a virtual interface member combines per-instance
                    // terms gated by the handle with the selected value itself.
                    // Publish blocking writes to the members and the selector
                    // before the next statement can retarget the wait (9.4.2).
                    if items.iter().any(super::virtual_interfaces::member_gate) {
                        observe(items, true);
                        return;
                    }
                    // An event list can combine module signals with operands
                    // in the current frame. A frame comparison samples the
                    // whole list at each change, including the plain items.
                    let mut reads = HashSet::default();
                    for item in items {
                        if !matches!(item.expr, sv::ir::Expr::Ident(_)) || item.iff.is_some() {
                            expr_idents(&item.expr, &mut reads);
                            if let Some(iff) = &item.iff {
                                expr_idents(iff, &mut reads);
                            }
                        }
                    }
                    let independent = !reads.is_empty() && {
                        let locals = locals.get_or_insert_with(|| {
                            module
                                .locals()
                                .iter()
                                .map(|local| &local.name)
                                .chain(
                                    module
                                        .subroutines()
                                        .iter()
                                        .flat_map(|sub| &sub.automatic_locals),
                                )
                                .collect::<HashSet<_>>()
                        });
                        reads.iter().any(|name| locals.contains(name))
                    };
                    observe(items, independent);
                }
                if let sv::ir::Stmt::Fork {
                    join: celox_design::ForkJoin::Arm,
                    branches,
                    ..
                } = stmt
                {
                    for child in branches.iter().flatten() {
                        child.walk(&mut |stmt| {
                            if let sv::ir::Stmt::WaitEvent(items) = stmt {
                                observe(items, true);
                            }
                        });
                    }
                }
            });
        }
        armed_inputs
    }

    // Lowerings without the complete SystemVerilog hierarchy still follow
    // local continuous assignments. The complete design traces drivers in
    // event_inputs together with the instance bindings.
    fn include_drivers(module: &sv::ir::Module, armed_inputs: &mut HashSet<String>) {
        let mut callees = None;
        // A continuous assignment is sensitive to its source expression
        // (IEEE 1800-2023 4.9.1). Follow its inputs back to the writers
        // so an intermediate pulse reaches a sampled expression too.
        if !armed_inputs.is_empty() && !module.assignments().is_empty() {
            let mut drivers = HashMap::<&str, Vec<_>>::default();
            for assign in module.assignments() {
                drivers.entry(assign.lhs()).or_default().push(assign.rhs());
            }
            let mut pending: Vec<_> = armed_inputs.iter().cloned().collect();
            while let Some(name) = pending.pop() {
                let Some(expressions) = drivers.remove(name.as_str()) else {
                    continue;
                };
                let callees = callees.get_or_insert_with(|| Subroutines::of(module));
                let mut reads = HashSet::default();
                for expr in expressions {
                    super::ff::collect_level_reads(expr, &mut reads, |name| {
                        callees.get(name).map(Arc::as_ref)
                    });
                }
                for read in reads {
                    if armed_inputs.insert(read.clone()) {
                        pending.push(read);
                    }
                }
            }
        }
    }

    /// A fused edge process coalesces successive writes. An independent
    /// event control can re-arm between them, so run the writer as a
    /// scheduler process when one of its targets is observed.
    pub(super) fn writes_armed_input(
        &self,
        module: &sv::ir::Module,
        process: &sv::ir::FfProcess,
    ) -> bool {
        if self.armed_inputs.is_empty() {
            return false;
        }
        let mut written = HashSet::default();
        written_names_with_calls(module, process.body(), &mut written);
        !self.armed_inputs.is_disjoint(&written)
    }

    /// Include writers in other instances when an independent control may
    /// rearm between consecutive updates of the same port or shared value.
    pub(super) fn shared_armed_inputs(
        module: &sv::ir::Module,
        shared: SharedAlways<'_>,
    ) -> HashSet<String> {
        if let event_inputs::Shared::Bound {
            signals,
            properties,
        } = shared.event_inputs
        {
            let mut inputs = signals.cloned().unwrap_or_default();
            inputs.extend(properties.iter().cloned());
            return inputs;
        }
        let mut inputs = Self::event_roots(module);
        if matches!(shared.event_inputs, event_inputs::Shared::Ports) {
            inputs.extend(module.ports().iter().map(|port| port.name().to_owned()));
            inputs.extend(shared.foreign_references.iter().cloned());
            inputs.extend(
                module
                    .signals()
                    .iter()
                    .filter(|s| s.package_variable().is_some())
                    .map(|s| s.name().to_owned()),
            );
            for connection in module
                .instances()
                .iter()
                .flat_map(|instance| instance.port_connections())
            {
                if let Some(expr) = connection.actual_expr() {
                    expr_idents(expr, &mut inputs);
                } else {
                    inputs.insert(connection.actual().to_owned());
                }
            }
        }
        Self::include_drivers(module, &mut inputs);
        inputs
    }

    pub fn new(module: &sv::ir::Module, shared: SharedAlways<'_>) -> Self {
        let mut inputs = Self::shared_armed_inputs(module, shared);
        let subroutines = Subroutines::of(module);
        // The names the subroutines write, found as a lowering finds the
        // callees: by these tables.
        let calls = TableCalls {
            subroutines: &subroutines,
            dpi_imports: module
                .dpi_imports()
                .iter()
                .map(|import| (import.name(), import))
                .collect(),
        };
        if !inputs.is_empty() && !matches!(shared.event_inputs, event_inputs::Shared::Bound { .. })
        {
            let refs = event_inputs::references(module, &calls);
            loop {
                let last = inputs.len();
                for (formal, actuals) in &refs {
                    if inputs.contains(formal) || actuals.iter().any(|name| inputs.contains(name)) {
                        inputs.insert(formal.clone());
                        inputs.extend(actuals.iter().cloned());
                    }
                }
                if inputs.len() == last {
                    break;
                }
            }
        }
        let written_names = super::WrittenNames::of(&calls, subroutines.values().map(Arc::as_ref));
        Self {
            no_covergroups: shared.no_covergroups,
            no_element_references: shared.no_element_references,
            armed_inputs: Arc::new(inputs),
            written_names: Arc::new(written_names),
            subroutines: Arc::new(subroutines),
            constant_functions: sv::RuntimeConstantFunctions::table(module),
        }
    }
}

/// The subroutines and DPI-C imports of [`ModuleTables`], as a
/// [`ProcModule`] finds them by name.
struct TableCalls<'a> {
    subroutines: &'a Subroutines,
    dpi_imports: HashMap<&'a str, &'a sv::ir::DpiImport>,
}

impl super::CallDefinitions for TableCalls<'_> {
    fn subroutine(&self, name: &str) -> Option<&sv::ir::Subroutine> {
        self.subroutines.get(name).map(Arc::as_ref)
    }

    fn dpi_import(&self, name: &str) -> Option<&sv::ir::DpiImport> {
        self.dpi_imports.get(name).copied()
    }
}

impl<'a> ProcModule<'a> {
    pub(super) fn fixed_structure(&self, id: SourceVarId) -> Option<&'a sv::ast::Type> {
        self.fixed_memories.get(&self.declared(id))?.structure
    }

    /// The lowering state of `module`, whose tables `tables` are.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        module: &'a sv::ir::Module,
        tables: &ModuleTables,
        variables: &'a mut HashMap<SourceVarId, SvVariable>,
        name_to_id: &'a mut VariableNames,
        constants: &'a HashMap<String, i128>,
        parameter_types: &'a HashMap<String, (usize, bool)>,
        four_state: bool,
        warnings: &'a mut Vec<crate::warning::PendingWarning>,
    ) -> Self {
        let next_id = SourceVarId(
            variables
                .keys()
                .map(|id| id.0 + 1)
                .max()
                .unwrap_or_default(),
        );
        let dpi_imports = module
            .dpi_imports()
            .iter()
            .map(|import| (import.name().to_string(), import.clone()))
            .collect();
        let declarations = module
            .ports()
            .iter()
            .map(|port| (port.name(), port.r#type(), port.clocking_input()))
            .chain(
                module
                    .signals()
                    .iter()
                    .map(|signal| (signal.name(), signal.r#type(), signal.clocking_input())),
            )
            .chain(
                module
                    .locals()
                    .iter()
                    .map(|local| (local.name.as_str(), &local.r#type, None)),
            );
        let mut queue_events = HashSet::default();
        let mut class_handles = HashSet::default();
        let mut dpi_sequence_layouts = HashMap::default();
        let dpi_arrays = module.dpi_imports().iter().any(|import| {
            import
                .arguments()
                .iter()
                .any(|arg| !arg.dimensions().is_empty())
        });
        let mut clocking_inputs = HashMap::default();
        let mut fixed_memories = HashMap::default();
        for (name, r#type, clocking_input) in declarations {
            let Some(&id) = name_to_id.get(name) else {
                continue;
            };
            if let Some(skew) = clocking_input {
                clocking_inputs.insert(id, skew);
            }
            if r#type.unpacked_ranges().is_empty()
                && r#type
                    .container()
                    .is_some_and(|ty| ty.contains_element_references())
            {
                queue_events.insert(id);
            }
            if r#type.class().is_some() && r#type.container().is_none() {
                class_handles.insert(id);
            }
            if dpi_arrays && let Some(layout) = r#type.container() {
                dpi_sequence_layouts.insert(
                    id,
                    DpiSequence::Declared {
                        ty: layout,
                        slice: false,
                    },
                );
            }
            let bounds: Option<Vec<_>> = r#type
                .unpacked_ranges()
                .iter()
                .map(|range| super::unpacked_range_bounds(range, constants, parameter_types))
                .collect();
            if let Some(bounds) = bounds.filter(|bounds| !bounds.is_empty()) {
                fixed_memories.insert(
                    id,
                    FixedMemory {
                        bounds,
                        enumeration: r#type.enumeration(),
                        structure: r#type.packed_structure(),
                    },
                );
            }
        }
        let forceable: HashMap<_, _> = variables
            .iter()
            .filter_map(|(&enabled, var)| {
                let slot = var.force_control?;
                if slot.role != super::ForceSlotRole::Enable {
                    return None;
                }
                let value = variables.iter().find_map(|(&id, var)| {
                    var.force_control
                        .is_some_and(|other| {
                            other.target == slot.target && other.role == super::ForceSlotRole::Value
                        })
                        .then_some(id)
                })?;
                Some((slot.target, (enabled, value)))
            })
            .collect();
        let force_holds = variables
            .iter()
            .filter_map(|(&id, var)| {
                var.force_control
                    .filter(|slot| slot.role == super::ForceSlotRole::Hold)
                    .map(|slot| (slot.target, id))
            })
            .collect();
        let procedurally_forced = variables
            .values()
            .filter_map(|var| var.force_control.filter(|slot| slot.procedural))
            .map(|slot| slot.target)
            .collect();
        Self {
            forceable,
            force_holds,
            procedurally_forced,
            variables,
            name_to_id,
            storage: None,
            next_id,
            constants,
            parameter_types,
            subroutines: Arc::clone(&tables.subroutines),
            armed_inputs: Arc::clone(&tables.armed_inputs),
            written_names: Arc::clone(&tables.written_names),
            instance_aliases: module.instance_aliases(),
            constant_functions: sv::RuntimeConstantFunctions::with_table(
                &tables.constant_functions,
                constants,
                four_state,
            ),
            dpi_imports,
            externs: Externs::default(),
            four_state,
            no_covergroups: tables.no_covergroups,
            no_element_references: tables.no_element_references,
            program: module.is_program(),
            created: Vec::new(),
            initial_strings: Vec::new(),
            string_literals: HashMap::default(),
            temp_counter: 0,
            capture_counter: 0,
            runtime: RuntimeReports::default(),
            site_home: None,
            function_sites: FunctionSites::default(),
            box_changes: Vec::new(),
            event_assignments: Vec::new(),
            clocking_inputs,
            fixed_memories,
            queue_events,
            class_handles,
            dpi_sequence_layouts,
            dpi_properties: module.dpi_properties().collect(),
            warnings,
            calls: None,
            suspending_subroutines: Default::default(),
            activation_bindings: Vec::new(),
        }
    }

    /// Return (or allocate) a hidden module-level `StrRef` slot initialized
    /// with the interned handle of `bytes` at startup.
    pub fn string_literal(&mut self, bytes: Vec<u8>) -> (SourceVarId, String) {
        if let Some(existing) = self.string_literals.get(&bytes) {
            return existing.clone();
        }
        let mut index = self.initial_strings.len();
        while self
            .name_to_id
            .contains_key(&format!("{STRING_LITERAL_PREFIX}{index}]"))
        {
            index += 1;
        }
        let name = format!("{STRING_LITERAL_PREFIX}{index}]");
        let id = self.hidden(name.clone(), celox_design::HANDLE_WIDTH, false, false);
        self.variables
            .get_mut(&id)
            .expect("a new string literal slot")
            .value_kind = celox_design::ValueKind::StrRef;
        self.initial_strings.push(InitialStateValue {
            address: id,
            data: InitialStateData::String(bytes.clone()),
        });
        self.string_literals.insert(bytes, (id, name.clone()));
        (id, name)
    }

    /// Report a warning of the statement at `site`.
    pub fn warn(&mut self, kind: crate::FrontendWarningKind, site: Option<&sv::ir::SourceSpan>) {
        self.warnings.push((kind, site.cloned()));
    }

    /// Register a runtime event site and return its local number.
    pub fn event_site(&mut self, mut site: RuntimeEventSite) -> u32 {
        // A site the statement makes, a synthesized one included, names the
        // statement's home.
        if site.home.is_none() {
            site.home = self.site_home.clone();
        }
        self.runtime.event_sites.push(site);
        (self.runtime.event_sites.len() - 1) as u32
    }

    /// Reuse a guard's diagnostic across all sites in this lowering.
    pub fn guard_error(&mut self, message: String) -> i64 {
        if let Some(&code) = self.runtime.guard_codes.get(&message) {
            return code;
        }
        let code = self.runtime_error(message.clone());
        self.runtime.guard_codes.insert(message, code);
        code
    }

    /// Register a site-specific runtime error and return its local code.
    pub fn runtime_error(&mut self, message: String) -> i64 {
        let code = self.runtime.errors.len() as i64 + 1;
        self.runtime.errors.insert(
            code,
            RuntimeErrorInfo {
                message,
                signals: Vec::new(),
            },
        );
        code
    }

    /// A fresh key for an observer capture.
    pub fn capture_key(&mut self) -> u64 {
        self.capture_counter += 1;
        self.capture_counter
    }

    pub fn id(&self, name: &str) -> Option<SourceVarId> {
        self.name_to_id.get(name).copied()
    }

    /// The enable and value controls of a forced variable: every write of
    /// the variable takes them into account.
    pub fn force_controls(&self, id: SourceVarId) -> Option<(SourceVarId, SourceVarId)> {
        self.forceable.get(&id).copied()
    }

    /// The controls a read of variable `id` takes into account: those of a
    /// host force. A procedural force stores its value in the variable.
    pub fn force_read_controls(&self, id: SourceVarId) -> Option<(SourceVarId, SourceVarId)> {
        if self.procedurally_forced.contains(&id) {
            return None;
        }
        self.force_controls(id)
    }

    /// Whether a read of some variable takes force controls into account.
    pub fn forces_reads(&self) -> bool {
        self.forceable.len() > self.procedurally_forced.len()
    }

    pub fn var(&self, id: SourceVarId) -> &SvVariable {
        &self.variables[&id]
    }

    /// A clocking input supplies the value its clocking block sampled.
    /// A second Preponed copy would read the preceding edge (16.5.1).
    pub fn clocking_sample(&self, id: SourceVarId) -> Result<bool, sv::AnalyzerError> {
        use sv::ir::ClockingInputSkew;
        match self.clocking_inputs.get(&id) {
            None => Ok(false),
            Some(ClockingInputSkew::OneStep) => Ok(true),
            Some(ClockingInputSkew::Other) => Err(sv::AnalyzerError::InvalidClocking(
                "a sampled clocking input requires #1step skew (IEEE 1800-2023 16.5.1)".into(),
            )),
        }
    }

    pub fn is_hidden(&self, id: SourceVarId) -> bool {
        self.variables.get(&id).is_some_and(|var| var.hidden)
    }

    /// Whether `id` is the assertion control state that `$asserton` and
    /// `$assertoff` assign (IEEE 1800-2023 20.11). A process checks it before
    /// each assertion, but it is no expression of the process's source, so
    /// it is not part of an implicit sensitivity (9.2.2.2.1, 9.4.2.2).
    pub fn is_assertion_control(&self, id: SourceVarId) -> bool {
        self.variables
            .get(&id)
            .is_some_and(|var| matches!(var.path.as_slice(), [name] if name == sv::ASSERTIONS_OFF))
    }

    pub fn subroutine(&self, name: &str) -> Option<&sv::ir::Subroutine> {
        self.subroutines.get(name).map(Arc::as_ref)
    }

    /// The local index of the extern function `import` links to. Imports
    /// of one C name with different prototypes get separate entries, which
    /// design assembly reports as a conflict.
    pub fn extern_function(&mut self, import: &sv::ir::DpiImport) -> u32 {
        self.externs.extern_function(import)
    }
}

impl Externs {
    pub(super) fn extern_function(&mut self, import: &sv::ir::DpiImport) -> u32 {
        let function = dpi_function(import);
        let index = self
            .functions
            .iter()
            .position(|known| *known == function)
            .unwrap_or_else(|| {
                self.functions.push(function);
                self.functions.len() - 1
            });
        u32::try_from(index).expect("extern function count fits u32")
    }
}

pub(super) fn dpi_function(import: &sv::ir::DpiImport) -> ExternFunction {
    let extern_type = |r#type: sv::ir::DpiType| match r#type {
        sv::ir::DpiType::Bit => ExternType::Bit,
        sv::ir::DpiType::Logic => ExternType::Logic,
        sv::ir::DpiType::Integer { width, signed } => ExternType::Integer { width, signed },
        sv::ir::DpiType::Real => ExternType::Real,
        sv::ir::DpiType::Shortreal => ExternType::Shortreal,
        sv::ir::DpiType::String => ExternType::String,
        sv::ir::DpiType::BitVector { width, .. } => ExternType::BitVector { width },
        sv::ir::DpiType::LogicVector { width, .. } => ExternType::LogicVector { width },
        sv::ir::DpiType::Chandle => ExternType::Chandle,
    };
    ExternFunction {
        name: import.c_name().to_string(),
        signature: ExternSignature {
            pure: import.is_pure(),
            result: import.return_type().map(extern_type),
            arguments: import
                .arguments()
                .iter()
                .map(|argument| {
                    if argument.is_array() || argument.structure().is_some() {
                        ExternType::Aggregate {
                            open: argument.is_open(),
                            dimensions: argument.dimensions().len(),
                            width: if argument.open_packed() {
                                0
                            } else {
                                argument.r#type().width()
                            },
                            structure: argument.structure().is_some(),
                            layout: argument.aggregate_layout(),
                        }
                    } else {
                        extern_type(argument.r#type())
                    }
                })
                .collect(),
            directions: import
                .arguments()
                .iter()
                .map(|argument| match argument.direction() {
                    sv::ir::DpiDirection::Input => ExternDirection::Input,
                    sv::ir::DpiDirection::Output => ExternDirection::Output,
                    sv::ir::DpiDirection::Inout => ExternDirection::Inout,
                })
                .collect(),
        },
        // Celox's own reporting functions stay opaque, and so does an
        // argument the C code reaches through a pointer, which may be
        // the design's storage (35.5.6).
        isolated: !import.is_context()
            && import.builtin().is_none()
            && import.arguments().iter().all(|argument| {
                !argument.is_array()
                    && argument.direction() == sv::ir::DpiDirection::Input
                    && match argument.r#type() {
                        sv::ir::DpiType::Bit
                        | sv::ir::DpiType::Logic
                        | sv::ir::DpiType::Real
                        | sv::ir::DpiType::Shortreal
                        | sv::ir::DpiType::Integer { .. }
                        | sv::ir::DpiType::Chandle => true,
                        sv::ir::DpiType::String
                        | sv::ir::DpiType::BitVector { .. }
                        | sv::ir::DpiType::LogicVector { .. } => false,
                    }
            }),
    }
}

pub(super) fn const_idents(expr: &sv::ir::ConstExpr, names: &mut HashSet<String>) {
    match expr {
        sv::ir::ConstExpr::Ident(name) => {
            names.insert(name.clone());
        }
        sv::ir::ConstExpr::Literal(_) => {}
        sv::ir::ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_idents(expr, names);
            const_idents(msb, names);
            const_idents(lsb, names);
        }
        sv::ir::ConstExpr::Select { expr, bit } => {
            const_idents(expr, names);
            const_idents(bit, names);
        }
        sv::ir::ConstExpr::Function { args, .. } => {
            args.iter().for_each(|arg| const_idents(arg, names))
        }
        sv::ir::ConstExpr::Resize { expr, .. } | sv::ir::ConstExpr::Unary { expr, .. } => {
            const_idents(expr, names)
        }
        sv::ir::ConstExpr::Binary { left, right, .. } => {
            const_idents(left, names);
            const_idents(right, names);
        }
        sv::ir::ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_idents(condition, names);
            const_idents(then_expr, names);
            const_idents(else_expr, names);
        }
    }
}

/// The identifiers an expression reads.
pub(super) fn expr_idents(expr: &sv::ir::Expr, names: &mut HashSet<String>) {
    match expr {
        sv::ir::Expr::Ident(name) => {
            names.insert(name.clone());
        }
        sv::ir::Expr::Literal(_) => {}
        sv::ir::Expr::Select { expr, msb, lsb, .. } => {
            expr_idents(expr, names);
            const_idents(msb, names);
            const_idents(lsb, names);
        }
        sv::ir::Expr::Concat(parts) => parts.iter().for_each(|part| expr_idents(part, names)),
        sv::ir::Expr::RepeatConcat { count, parts } => {
            const_idents(count, names);
            parts.iter().for_each(|part| expr_idents(part, names));
        }
        sv::ir::Expr::Resize { expr, .. } | sv::ir::Expr::Unary { expr, .. } => {
            expr_idents(expr, names)
        }
        sv::ir::Expr::Binary { left, right, .. } => {
            expr_idents(left, names);
            expr_idents(right, names);
        }
        sv::ir::Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_idents(condition, names);
            expr_idents(then_expr, names);
            expr_idents(else_expr, names);
        }
        sv::ir::Expr::Call { args, .. } => args
            .iter()
            .flatten()
            .for_each(|arg| expr_idents(arg, names)),
        sv::ir::Expr::Inside { expr, items } => {
            expr_idents(expr, names);
            for item in items {
                item.exprs()
                    .into_iter()
                    .for_each(|operand| expr_idents(operand, names));
            }
        }
    }
}

/// Every identifier read or written anywhere in `subroutine`'s body or
/// parameter defaults. An `automatic` input formal outside this set is never
/// observed by an inlined call (IEEE 1800-2023 13.3).
pub(in crate::lowering) fn subroutine_referenced_names(
    subroutine: &sv::ir::Subroutine,
) -> HashSet<String> {
    let mut names = HashSet::default();
    let mut lvalues = HashSet::default();
    for param in &subroutine.params {
        if let Some(default) = &param.default {
            expr_idents(default, &mut names);
        }
    }
    for stmt in &subroutine.body {
        stmt.visit(
            &mut |expr| expr_idents(expr, &mut names),
            &mut |lhs| {
                lvalues.insert(lhs.name().to_string());
                if let sv::ir::LValue::Select {
                    msb,
                    lsb,
                    array_slice_width,
                    window,
                    ..
                } = lhs
                {
                    for expr in [
                        Some(msb),
                        Some(lsb),
                        array_slice_width.as_deref(),
                        window.as_ref().and_then(|w| w.at.as_deref()),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        const_idents(expr, &mut lvalues);
                    }
                }
            },
            &mut |_| {},
        );
    }
    names.extend(lvalues);
    names
}

/// Copy-in and copy-out transfer container contents independently of
/// any live references to the caller's or callee's elements.
pub(super) fn argument_value(param: &sv::ir::SubroutineParam, value: sv::ir::Expr) -> sv::ir::Expr {
    if copies_elements(param) {
        value.container_value()
    } else {
        value
    }
}

pub(super) fn copies_elements(param: &sv::ir::SubroutineParam) -> bool {
    param.r#type.unpacked_ranges().is_empty()
        && param
            .r#type
            .container()
            .is_some_and(|ty| ty.contains_element_references())
}

#[cfg(test)]
mod subroutines_tests {
    use super::*;

    fn table() -> Subroutines {
        Subroutines {
            module: "p".to_owned(),
            by_name: HashMap::default(),
            pruned: vec!["p::unreached".to_owned()].into(),
        }
    }

    #[test]
    #[should_panic(expected = "internal error: the lowering of `p` calls `p::unreached`")]
    fn a_lookup_of_a_subroutine_the_module_does_not_carry_stops() {
        table().contains_key("p::unreached");
    }

    #[test]
    fn indexed_and_direct_calls_use_the_same_declarations() {
        let source = r#"module Top;
            task automatic z; #1; endtask
            function automatic int a; return 42; endfunction
            initial begin z(); $display("%d", a()); end
        endmodule"#;
        let ir = sv::analyze_source(source, std::path::Path::new("calls.sv")).unwrap();
        let module = &ir.modules()[0];
        let table = Subroutines::of(module);
        let mut count = 0;
        for (expected, original) in declarations(module) {
            let (actual, indexed) = table.resolve(&original.name).unwrap();
            assert_eq!(actual, expected);
            assert!(std::ptr::eq(actual.resolve(module), indexed.as_ref()));
            count += 1;
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn a_lookup_of_a_name_the_module_never_had_misses() {
        // A DPI-C import, which the lowering looks up among the imports
        // next.
        assert!(table().get("c_function").is_none());
    }
}
