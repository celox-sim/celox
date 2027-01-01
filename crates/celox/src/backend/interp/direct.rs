//! Execute typed frontend expressions against the normal simulation image.
//! Processes keep their continuation in the image, so the runtime can use
//! its existing delay queue, event detection and checkpoint machinery.

#[cfg(hotspot_jit)]
mod jit;
#[cfg(hotspot_jit)]
pub(super) use jit::Compilation;
mod arrays;
mod comb_cache;
mod containers;
mod frame;
mod loops;
mod objects;
mod observer;
#[cfg(target_endian = "little")]
mod position;
#[cfg(target_endian = "little")]
mod scalar;
mod streams;
mod testbench;
mod vector;
use loops::Flow;

use super::*;
use crate::ir::{FrontendLookup, InstancePath, RuntimeDesign, RuntimeProgram};
use celox_design::{
    BinaryOp, ElaboratedDesign, InitialStateValue, InstanceId, ModuleId, ProcessSlots,
    ProcessStatus, RuntimeEventKind, RuntimeSchema, StateObjectId, UnaryOp, VarAtomBase,
};
use celox_frontend_core::direct::{Action, Expr, Input, Op, Plan, Process, Sample, Stmt};
use celox_state_layout::{LayoutInput, LayoutSource, MemoryLayoutMode, StateObjectLayout};
use observer::Observer;

#[test]
fn direct_casts_preserve_each_sign_plane_and_truncate_dirty_mux_arms() {
    let ones = |n: usize| (BigUint::from(1u8) << n) - 1u8;
    let source = [0, 1, 7, 32, 63, 64, 65, 127, 128, 129, 1025, 4097];
    for width in source {
        assert_eq!(low_mask(width), ones(width));
        for from in source {
            for signed in [false, true] {
                let cast = Expr {
                    width,
                    signed,
                    op: Op::Read(0),
                };
                let extend = |sign: bool| {
                    let bits = if sign {
                        ones(from)
                    } else {
                        ones(from.saturating_sub(1))
                    };
                    if signed && sign && from != 0 && width > from {
                        ones(width)
                    } else {
                        bits & ones(width)
                    }
                };
                for (data, mask) in [(false, false), (true, false), (false, true), (true, true)] {
                    let plane = |sign: bool| {
                        if sign {
                            ones(from)
                        } else {
                            ones(from.saturating_sub(1))
                        }
                    };
                    let value = SIRValue::new_four_state(plane(data), plane(mask));
                    let expected = SIRValue::new_four_state(extend(data), extend(mask));
                    assert_eq!(resize_direct(value.clone(), from, &cast), expected);
                    let known =
                        crate::interpreter::eval_mux(&SIRValue::new(1u8), &value, &value, 1, width);
                    assert_eq!(truncate_direct(value, width), known);
                }
            }
        }
    }
}

#[test]
fn direct_wide_mux_preserves_z_only_on_unambiguous_selection() {
    let source = "module Top(input logic [128:0] c,a,b,output wire [128:0] y);
                    assign y=c?a:b;
                endmodule";
    let mut sim = crate::Simulator::from_sv_sources(
        vec![(source, std::path::Path::new("wide_choice.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let top = BigUint::from(1u8) << 128usize;
    let lo = BigUint::from(1u8);
    let zero = BigUint::zero();
    let (a, b, c, y) = (
        sim.signal("a"),
        sim.signal("b"),
        sim.signal("c"),
        sim.signal("y"),
    );
    sim.set_four_state(a, top.clone(), lo.clone());
    sim.set_four_state(b, zero.clone(), lo.clone());
    for (data, mask, expected, unknown) in [
        (&zero, &zero, zero.clone(), lo.clone()),
        (&top, &zero, top.clone(), lo.clone()),
        (&top, &lo, top.clone(), lo.clone()),
        (&zero, &lo, &top | &lo, &top | &lo),
    ] {
        sim.set_four_state(c, data.clone(), mask.clone());
        assert_eq!(sim.get_four_state(y), (expected, unknown));
    }
}

// A direct identity cast records the extension on the result. In
// particular, repeating one unsigned bit sign-extends both planes before
// the enclosing expression applies its own sizing.
fn resize_direct(mut value: SIRValue, from: usize, cast: &Expr) -> SIRValue {
    if cast.width < from {
        return truncate_direct(value, cast.width);
    }
    if cast.signed && from > 0 && cast.width > from {
        let sign = value.payload.bit(from as u64 - 1);
        let unknown = value.mask.bit(from as u64 - 1);
        if sign || unknown {
            let high = low_mask(cast.width - from) << from;
            if sign {
                value.payload |= &high;
            }
            if unknown {
                value.mask |= high;
            }
        }
    }
    value
}

fn truncate_direct(mut value: SIRValue, width: usize) -> SIRValue {
    if value.payload.bits().max(value.mask.bits()) > width as u64 {
        let mask = low_mask(width);
        value.payload &= &mask;
        value.mask &= mask;
    }
    value
}

// Keep every significant bit through rounding. The ordinary floating
// point ALU accepts and returns only a single machine word.
fn wide_real(
    value: SIRValue,
    op: celox_design::FloatUnaryOp,
    precision: celox_design::FloatPrecision,
) -> SIRValue {
    use celox_design::{FloatPrecision as P, FloatUnaryOp as U};
    use num_bigint::BigInt;
    use num_traits::FromPrimitive;
    let known = &value.payload ^ (&value.payload & value.mask);
    match op {
        U::FromSigned { width } | U::FromUnsigned { width } => {
            let negative = matches!(op, U::FromSigned { .. }) && known.bit(width as u64 - 1);
            let mut integer = BigInt::from(known);
            if negative {
                integer -= BigInt::from(1u8) << width;
            }
            // num-bigint handles midpoint ties and overflow to infinity.
            // Convert directly to the requested precision to avoid double rounding.
            match precision {
                P::F32 => SIRValue::new(integer.to_f32().unwrap().to_bits()),
                P::F64 => SIRValue::new(integer.to_f64().unwrap().to_bits()),
            }
        }
        U::ToSigned { width, round } | U::ToUnsigned { width, round } => {
            let bits = known.iter_u64_digits().next().unwrap_or_default();
            let real = match precision {
                P::F32 => f64::from(f32::from_bits(bits as u32)),
                P::F64 => f64::from_bits(bits),
            };
            let rounded = if round { real.round() } else { real.trunc() };
            let integer = BigInt::from_f64(rounded).unwrap_or_default();
            // Mask after rounding so negatives wrap at the destination width.
            let bits = integer & BigInt::from(low_mask(width));
            SIRValue::new(bits.into_parts().1)
        }
        _ => unreachable!("only integer conversions have a wide floating point operand"),
    }
}

/// Retain the range of possible levels on either side of a bidirectional
/// switch whose strength is at least the other side's weakest drive.
fn resolve_channel(a: (u8, u8), b: (u8, u8)) -> (u8, u8) {
    let weakest = |(lo, hi): (u8, u8)| {
        if hi < 8 {
            hi
        } else if lo >= 8 {
            15 - lo
        } else {
            7
        }
    };
    let survivors = |(lo, hi): (u8, u8), limit: u8| {
        let zeros = lo <= limit;
        let ones = hi >= 15 - limit;
        (
            if zeros {
                lo
            } else if ones {
                lo.max(15 - limit)
            } else {
                15
            },
            if ones {
                hi
            } else if zeros {
                hi.min(limit)
            } else {
                0
            },
        )
    };
    let left = survivors(a, weakest(b));
    let right = survivors(b, weakest(a));
    (left.0.min(right.0), left.1.max(right.1))
}

struct Storage<'a>(&'a RuntimeProgram);

impl LayoutSource<AbsoluteAddr> for Storage<'_> {
    fn layout_input(&self, mode: MemoryLayoutMode) -> LayoutInput<AbsoluteAddr> {
        // Wait scans read these words on every round. Pack their homes
        // together so unchanged groups can be compared as contiguous runs.
        let mut access_rank = HashMap::default();
        let schema = &self.0.runtime_schema;
        if schema.processes.len() >= 64 {
            for site in &schema.wait_sites {
                for &(signal, _) in &site.terms {
                    access_rank.insert(signal, u32::MAX - 1);
                }
            }
            for watch in &schema.watches {
                for (_, counter) in watch.counters() {
                    access_rank.insert(counter, u32::MAX);
                }
            }
            // Event levels are sampled in topological order. Give them
            // distinct ranks so the layout can pack them in that order.
            // Domain counters are read in a separate scan. Keep them
            // adjacent after the levels, ahead of wait-only counters.
            let counters = schema.watches.iter().flat_map(|watch| {
                watch
                    .domains
                    .iter()
                    .filter_map(|&(_, kind)| watch.counter(kind))
            });
            for (rank, address) in self
                .0
                .design
                .events
                .ordered_events
                .iter()
                .copied()
                .chain(counters)
                .enumerate()
            {
                access_rank.insert(address, u32::try_from(rank).unwrap_or(u32::MAX));
            }
        }
        let mut requirements = celox_state_layout::LayoutRequirements::default();
        *requirements.sensed_signals_mut() = self.0.design.events.sensed_signals.clone();
        LayoutInput {
            state_objects: self
                .0
                .design
                .state_objects
                .iter()
                .map(|(&address, var)| StateObjectLayout {
                    address,
                    width: var.width,
                    is_4state: var.is_4state,
                })
                .collect(),
            num_events: self.0.design.events.ordered_events.len(),
            runtime_event_sites: self.0.runtime_schema.runtime_event_sites.clone(),
            working_addresses: Vec::new(),
            sparse_addresses: Vec::new(),
            unpacked_arrays: if mode == MemoryLayoutMode::ElementStrided {
                let mut arrays =
                    crate::backend::memory_layout::declared_strided_array_layouts(self.0);
                // Small densely packed arrays fit in one native value. Leave
                // padded or large RAMs in the element-addressable layout.
                arrays.retain(|_, a| a.element_width != a.element_stride * 8 || a.plane_size > 512);
                arrays
            } else {
                Default::default()
            },
            requirements,
            ff_referenced_addresses: Default::default(),
            lane_writers: Default::default(),
            access_rank,
            call_stack: None,
        }
    }
}

pub(super) struct Domain {
    body: Arc<Vec<Stmt>>,
    pending: Vec<Write>,
    // Complete ordered NBA batches, one per group, including sampled
    // dynamic destinations. Allocate them only on a sparse timed edge.
    retained: Vec<Vec<Write>>,
    sampled: ClockSample,
    #[cfg(hotspot_jit)]
    edge: Option<Box<jit::Edge>>,
    superseded: std::collections::VecDeque<Batch>,
}

// The domain can have a compiled split edge even when a combined
// transition sampled through the interpreter. Publish only what ran.
#[derive(PartialEq, Eq)]
enum ClockSample {
    Idle,
    Writes,
    Retained,
    #[cfg(hotspot_jit)]
    Native,
}

enum Batch {
    Writes(Vec<Write>),
    #[cfg(hotspot_jit)]
    Native(jit::Saved),
}

struct Nba {
    site: usize,
    value: SignalSlot,
    pending: Option<SignalSlot>,
    position: Option<celox_design::NbaPosition<SignalSlot>>,
    delay: Option<SignalSlot>,
    string_index: Option<SignalSlot>,
}

// Direct combinational procedures emit their own queue flush before
// testing a guard. Unlike an observed SIR capture, there is no observer
// entry for those records. Only an entirely combinational set of
// nonfatal deferred sites can mature in the native slot-end service.
fn direct_comb_deferrals(plan: &Plan) -> bool {
    fn collect(stmt: &Stmt, pending: &mut crate::HashSet<usize>) {
        match stmt {
            Stmt::Emit(site, _) => {
                pending.remove(site);
            }
            Stmt::OnChange(_, body, _) | Stmt::Block(body) | Stmt::Call(body) => {
                for s in body {
                    collect(s, pending);
                }
            }
            Stmt::If(_, yes, no) => {
                for s in yes.iter().chain(no) {
                    collect(s, pending);
                }
            }
            Stmt::Loop { body, step, .. } => {
                for s in body.iter().chain(step) {
                    collect(s, pending);
                }
            }
            Stmt::Active(s) | Stmt::Blocking(s) => collect(s, pending),
            _ => {}
        }
    }
    let mut pending = crate::HashSet::default();
    for (i, site) in plan.sites.iter().enumerate() {
        let Some(deferred) = site.deferred else {
            continue;
        };
        if site.kind.is_fatal()
            || !matches!(
                deferred,
                celox_design::DeferredSite::FlushPoint | celox_design::DeferredSite::Action { .. }
            )
        {
            return false;
        }
        pending.insert(i);
    }
    if pending.is_empty()
        || plan
            .processes
            .iter()
            .any(|p| p.assertion || p.program.is_some())
    {
        return false;
    }
    for s in &plan.comb {
        collect(s, &mut pending);
        if pending.is_empty() {
            return true;
        }
    }
    false
}

// A single writer to an unobserved internal variable can stage its NBA
// inline. A port or a second writer requires ordered publication. Include
// combinational readers since they may feed a wait or a clock.
fn inline_nbas(plan: &Plan) -> Vec<bool> {
    use celox_frontend_core::VariableKind;
    let mut flags: Vec<bool> = plan
        .variables
        .iter()
        .map(|var| var.var_kind == VariableKind::Variable)
        .collect();
    let mut seen = vec![false; flags.len()];
    for stmt in &plan.comb {
        stmt.visit(&mut |v| flags[v] = false, &mut |_| {});
    }
    for &(clock, _) in &plan.ff {
        flags[clock] = false;
    }
    for p in &plan.processes {
        for &(signal, _) in p.waits.iter().flatten() {
            flags[signal] = false;
        }
        if let Some(frame) = &p.frame {
            for &(_, _, gate) in &frame.gates {
                flags[gate] = false;
            }
        }
        for action in &p.actions {
            match action {
                Action::Nonblocking(i, pos, _, _, delay, character, _) => {
                    flags[*i] &= p.program.is_none()
                        && p.frame.is_none()
                        && character.is_none()
                        && matches!((pos, delay), (Sample::Fixed(_), Sample::Fixed(0)))
                        && !seen[*i];
                    seen[*i] = true;
                }
                Action::Assign(i, _) => flags[*i] = false,
                Action::Execute(stmt) | Action::ForceStore(stmt) => {
                    stmt.visit(&mut |_| {}, &mut |v| flags[v] = false)
                }
                _ => {}
            }
        }
    }
    flags
}

struct Kernel {
    process: Process,
    // Static frame binding can drop the schema's frame descriptor
    // before the background compiler resolves the stream address.
    #[cfg(hotspot_jit)]
    random_slot: Option<AbsoluteAddr>,
    signed_random: Option<SignalSlot>,
    random: Option<(SignalSlot, u32)>,
    resume: SignalSlot,
    delay: SignalSlot,
    status: SignalSlot,
    nonblocking: HashMap<usize, Nba>,
    continuations: Vec<usize>,
    /// Callable resume labels 1..=waits are reserved for clock and reset waits.
    waits: usize,
    loop_entries: Vec<usize>,
    loop_count: Option<SignalSlot>,
}

impl Kernel {
    // A branch after the wait may only go forward. Finishing the body
    // restarts the loop, and only sampling may precede its one event wait.
    // Every successful entry thus returns Wait(0), including its first run.
    // A level-sensitive root may yield to Inactive once before it
    // starts looping. Both nonzero resume IDs execute the same body:
    // one starts at pc 1 and the other jumps there from the last pc.
    // Every forward branch must reach the trailing samples and wait.
    fn delayed_wait(&self) -> Option<(&[Action], &[Action])> {
        let p = &self.process;
        let [
            Action::Delay(0),
            actions @ ..,
            Action::Wait(0),
            Action::Jump(1),
        ] = p.actions.as_slice()
        else {
            return None;
        };
        if p.repeats
            || p.deadline.is_some()
            || p.waits.len() != 1
            || p.program.is_some()
            || p.frame.is_some()
            || p.assertion
            || p.kind != celox_design::ProcessKind::Regular
            || self.loop_count.is_some()
            || self.continuations != [0, 1, p.actions.len() - 1]
        {
            return None;
        }
        let sample = actions
            .iter()
            .position(|a| matches!(a, Action::Sample(..)))
            .unwrap_or(actions.len());
        let (body, samples) = actions.split_at(sample);
        if !samples
            .iter()
            .all(|a| matches!(a, Action::Sample(_, e) if comb_cache::pure(e)))
        {
            return None;
        }
        for (index, action) in body.iter().enumerate() {
            // PC zero is the initial delay. A branch to the first
            // sample is safe, a branch past it would leave stale data.
            let forward = |next: usize| next > index + 1 && next <= body.len() + 1;
            match action {
                Action::Assign(_, e) if comb_cache::pure(e) => {}
                Action::Execute(Stmt::Store(_, pos, _, e))
                    if comb_cache::pure(pos) && comb_cache::pure(e) => {}
                Action::IfFalse(e, next) if forward(*next) && comb_cache::pure(e) => {}
                Action::Jump(next) if forward(*next) => {}
                _ => return None,
            }
        }
        Some((body, samples))
    }

    fn rearms_first_wait(&self) -> bool {
        let p = &self.process;
        if !p.repeats
            || p.deadline.is_some()
            || p.waits.len() != 1
            || p.program.is_some()
            || p.frame.is_some()
            || p.assertion
            || p.kind != celox_design::ProcessKind::Regular
        {
            return false;
        }
        let mut waiting = false;
        for (pc, a) in p.actions.iter().enumerate() {
            match a {
                Action::Wait(0) if !waiting => waiting = true,
                Action::Sample(_, e) if comb_cache::pure(e) => {}
                Action::Assign(_, e) if waiting && comb_cache::pure(e) => {}
                Action::Execute(Stmt::Store(_, pos, _, e))
                    if waiting && comb_cache::pure(pos) && comb_cache::pure(e) => {}
                Action::IfFalse(e, next) if waiting && *next > pc && comb_cache::pure(e) => {}
                Action::Jump(next) if waiting && *next > pc => {}
                _ => return false,
            }
        }
        waiting
    }

    fn entry(&self, pc: usize) -> usize {
        if self.waits != 0 {
            let (persistent, services) = self.continuations.split_at(self.waits + 1);
            return persistent.binary_search(&pc).unwrap_or_else(|_| {
                persistent.len() + services.binary_search(&pc).expect("host call continuation")
            });
        }
        // An NBA's optional flush entry shares its PC with a preceding
        // suspension. That suspension must resume at the earlier entry.
        let index = self.continuations.partition_point(|&entry| entry < pc);
        debug_assert_eq!(self.continuations[index], pc);
        index
    }
}

pub(super) struct Program {
    pub(super) nba_forces: HashMap<SignalSlot, (SignalSlot, SignalSlot)>,
    functions: Arc<HashMap<usize, celox_frontend_core::direct::Function>>,
    #[cfg(hotspot_jit)]
    jit: Option<jit::Source>,
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    transitions: Option<Box<jit::Transitions>>,
    signals: Arc<Vec<SignalSlot>>,
    observer: Arc<Observer>,
    startup: Vec<Vec<Action>>,
    initial_waits: Option<Box<observer::InitialWaits<SignalSlot>>>,
    comb: Arc<Vec<Stmt>>,
    startup_statuses: Vec<SignalSlot>,
    after_initials: Vec<bool>,
    startup_released: bool,
    pub(super) cache: comb_cache::Cache,
    #[cfg(hotspot_jit)]
    comb_warmup: usize,
    reactive_comb: bool,
    feedback: Vec<celox_frontend_core::direct::Feedback>,
    pub(super) domains: Vec<Domain>,
    kernels: Arc<Vec<Kernel>>,
    expressions: Arc<Vec<(SignalSlot, Expr)>>,
    sites: Vec<(RuntimeEventKind, bool, bool)>,
    time: Option<SignalSlot>,
}

/// Projection from physical process indices after direct optimization to
/// the plan that was published. A shared wait owns several suspensions.
#[derive(Default)]
pub(crate) struct Projection {
    pub origins: Vec<usize>,
    pub wait_owner: Vec<usize>,
    /// Random state survives even when a private frame is bound statically.
    #[cfg(hotspot_jit)]
    pub random: HashMap<usize, (AbsoluteAddr, Option<AbsoluteAddr>)>,
    /// Stable cross-slot stops of the optimized kernels, by physical owner.
    #[cfg(hotspot_jit)]
    pub suspensions: Vec<Vec<Suspension>>,
    /// The dispatch tables actually used by the callable Veryl kernels.
    #[cfg(hotspot_jit)]
    pub testbench: Vec<celox_frontend_veryl::direct::Dispatch>,
    pub aliases: HashMap<celox_frontend_core::SourceAddr, AbsoluteAddr>,
}

#[cfg(hotspot_jit)]
pub(crate) struct Suspension {
    pub entry: usize,
    pub kind: celox_frontend_core::direct::SuspensionKind,
}

#[cfg(hotspot_jit)]
impl Suspension {
    /// Walk the direct CFG before binding entry points. Inlined returns,
    /// disables and loop exits can jump over whole calls. Their actions
    /// still reserve PCs, but cannot suspend and need no native entry.
    fn reachable(actions: &[Action]) -> Vec<bool> {
        let mut live = vec![false; actions.len()];
        let mut work = vec![0];
        while let Some(pc) = work.pop() {
            let Some(action) = actions.get(pc) else {
                continue;
            };
            if std::mem::replace(&mut live[pc], true) {
                continue;
            }
            match action {
                Action::Jump(target) => work.push(*target),
                Action::EnterCall(_) => work.extend([pc + 1, pc + 2]),
                Action::ReturnCall => {}
                Action::IfFalse(_, target) | Action::Postponed(target) => {
                    work.extend([pc + 1, *target]);
                }
                Action::Fork { count, .. } => work.extend(pc + 1..=pc + 1 + usize::from(*count)),
                Action::EndChild | Action::EndPostponed | Action::Exit | Action::Finish => {}
                _ => work.push(pc + 1),
            }
        }
        live
    }

    fn collect(process: &Process) -> Vec<Self> {
        if !process.can_resume_after_initialization() {
            return Vec::new();
        }
        use celox_frontend_core::direct::SuspensionKind::*;
        // Include the slots reserved for NBAs and fork children.
        let entries: Vec<_> = process.continuations().collect();
        let reachable = Self::reachable(&process.actions);
        process
            .actions
            .iter()
            .enumerate()
            .filter(|(pc, _)| reachable[*pc])
            .filter_map(|(pc, action)| {
                let mut extra = 0;
                let kind = match action {
                    Action::Fork {
                        count,
                        join: celox_design::ForkJoin::All | celox_design::ForkJoin::Any,
                        ..
                    } => {
                        extra = usize::from(*count);
                        Join
                    }
                    Action::WaitFork => Join,
                    Action::Delay(1..) | Action::Pause(..) => Timer,
                    Action::Wait(site) | Action::LevelWait(site) | Action::Pending(site) => {
                        Event(*site)
                    }
                    Action::Host(word) => {
                        let (op, site) = process.blocking_request(*word)?;
                        Request(op, site)
                    }
                    _ => return None,
                };
                Some(Self {
                    entry: entries.partition_point(|&e| e <= pc) + extra,
                    kind,
                })
            })
            .collect()
    }
}

impl InterpBackend {
    pub(crate) fn initialize_direct(&mut self) -> Exec {
        self.run_direct(|program, backend| {
            program.cache.invalidate();
            program.initialize(backend)
        })
        .unwrap_or(Ok(()))
    }

    /// Arm four-state level-sensitive blocks against the declaration
    /// values before continuous drivers or the host can change them.
    pub(crate) fn arm_direct(&mut self) {
        if !self.four_state {
            return;
        }
        if let Some(program) = self.direct.take() {
            for (index, stmt) in program.comb.iter().enumerate() {
                if matches!(stmt, Stmt::OnChange(_, _, None)) {
                    program.observer.changed(self, index);
                }
            }
            self.direct = Some(program);
        }
    }

    pub(crate) fn direct(
        plan: Plan,
        options: &SimulatorOptions,
        record_waveforms: bool,
        tiered: bool,
    ) -> Result<(Self, RuntimeProgram), SimulatorError> {
        Self::bind_direct(plan, options, record_waveforms, tiered, None)
    }

    pub(crate) fn bind_direct(
        mut plan: Plan,
        options: &SimulatorOptions,
        record_waveforms: bool,
        _tiered: bool,
        mut projection: Option<&mut Projection>,
    ) -> Result<(Self, RuntimeProgram), SimulatorError> {
        if let Some(map) = &mut projection {
            map.origins = (0..plan.processes.len()).collect();
            frame::fold_initializers(&mut plan, &mut map.origins);
            map.origins.truncate(plan.processes.len());
            map.wait_owner = (0..plan.processes.len()).collect();
        } else {
            frame::fold_initializers(&mut plan, &mut []);
        }
        let direct_comb_deferrals = _tiered && direct_comb_deferrals(&plan);
        // Trace readers need dense array storage and every private signal
        // even when the trace is opened after time zero by a source task.
        let record_waveforms = record_waveforms
            || plan
                .processes
                .iter()
                .filter_map(|p| p.frame.as_ref())
                .any(|frame| {
                    frame
                        .requests
                        .iter()
                        .any(|site| site.kind == celox_design::HostRequestKind::Vcd)
                });
        let forwarded = if plan.comb.len() >= 64
            && !record_waveforms
            && options.dead_store_policy == crate::DeadStorePolicy::PreserveTopPorts
            && options.signal_access.live_signals.is_empty()
            && options.signal_access.force_signals.is_empty()
            && !options.native_force_support
            && !options.observable_updates
        {
            plan.simplify_with_shared_waits(options.four_state, |member, owner| {
                if let Some(map) = &mut projection {
                    map.wait_owner[member] = owner;
                }
            })
        } else {
            Vec::new()
        };
        let inline = inline_nbas(&plan);
        let mut design = ElaboratedDesign {
            time_precision: plan.precision,
            hidden_root: plan.hidden_root,
            ..Default::default()
        };
        let mut lookup = FrontendLookup::default();
        let count = plan.variables.len();
        let mut addresses = Vec::with_capacity(count);
        let hidden_prefix = plan.hidden_root.then(|| format!("{}.", plan.name));
        let root = celox_frontend_core::direct::Instance {
            path: Vec::new(),
            first: 0,
            indexed: false,
            name: std::mem::take(&mut plan.name),
            scale: plan.scale,
        };
        let mut port_groups = Vec::new();
        let mut evcd_ports = std::mem::take(&mut plan.evcd_ports).into_iter();
        let mut instances = std::iter::once(root)
            .chain(std::mem::take(&mut plan.instances))
            .enumerate()
            .peekable();
        while let Some((id, instance)) = instances.next() {
            let owner = InstanceId(id);
            let module = ModuleId(id);
            if matches!(instance.path.as_slice(), [(name, 0)] if name.strip_suffix("::") == Some(instance.name.as_str()))
            {
                lookup.package_instances.insert(owner);
            }
            if instance.indexed {
                lookup.indexed_instances.insert(owner);
            }
            let end = instances.peek().map_or(count, |(_, next)| next.first);
            design.instance_time_scales.insert(owner, instance.scale);
            if let Some(ports) = evcd_ports.next() {
                port_groups.push((owner, instance.first, ports));
            }
            lookup
                .instance_ids
                .insert(InstancePath(instance.path), owner);
            lookup.instance_module.insert(owner, module);
            lookup.module_names.insert(module, instance.name);
            addresses.extend((instance.first..end).map(|index| AbsoluteAddr {
                instance_id: owner,
                var_id: StateObjectId((index - instance.first) as u32),
            }));
        }
        let addr = |index: usize| addresses[index];
        plan.populate_edges(&mut design.events, addr);
        for (&alias, &owner) in &plan.bindings {
            let info = &plan.variables[alias];
            let source = celox_frontend_core::SourceAddr {
                instance_id: addresses[alias].instance_id,
                var_id: info.id,
            };
            if let Some(map) = &mut projection {
                map.aliases.insert(source, addresses[owner]);
            }
            // Publish the child interface path before the binding drops
            // the formal. Hidden direct slots have an empty first component.
            if info.var_kind == crate::ir::VariableKind::Ref
                && info.path.len() > 1
                && !info.path[0].is_empty()
            {
                lookup.source_to_state.insert(source, addresses[owner]);
                lookup
                    .module_var_path_index
                    .entry(lookup.instance_module[&source.instance_id])
                    .or_default()
                    .entry(info.path.clone())
                    .and_modify(|v| *v = None)
                    .or_insert(Some(source.var_id));
            }
            addresses[alias] = addresses[owner];
        }
        let addr = |index: usize| addresses[index];
        for (owner, base, ports) in port_groups {
            design.evcd_ports.insert(
                owner,
                ports
                    .into_iter()
                    .map(|port| celox_design::EvcdPort {
                        address: addr(base + port.address.0 as usize),
                        name: port.name,
                        range: port.range,
                        output: port.output,
                        strengths: port.strengths,
                    })
                    .collect(),
            );
        }
        design.initial_state = plan
            .initial
            .into_iter()
            .map(|init| InitialStateValue {
                address: addr(init.address),
                data: init.data,
            })
            .collect();
        design.embedded_strings = plan
            .embedded_strings
            .into_iter()
            .map(|(id, bits)| (addr(id), bits))
            .collect();
        design.events.aliases = plan
            .aliases
            .into_iter()
            .map(|(alias, event)| (addr(alias), addr(event)))
            .collect();
        design.events.reset_clocks = plan
            .reset_clock_map
            .into_iter()
            .map(|(r, c)| (addr(r), addr(c)))
            .collect();
        let mut handles = HashMap::default();
        let mut domains = Vec::new();
        let mut schema = RuntimeSchema {
            runtime_event_sites: plan.sites,
            extern_functions: plan.extern_functions,
            initial_copies: plan
                .initial_copies
                .into_iter()
                .map(|(src, copy)| (addr(src), addr(copy)))
                .collect(),
            sample_shadows: plan
                .sample_shadows
                .into_iter()
                .map(|(src, copy)| (addr(src), addr(copy)))
                .collect(),
            dead_store_policy: options.dead_store_policy,
            ..Default::default()
        };
        schema.comb_writes.extend(forwarded.into_iter().map(addr));
        let mut watched = vec![false; count];
        for &address in &design.events.ordered_events {
            let event = InterpEventRef::from_parts(address, domains.len());
            let mut entries = celox_sir::EventEntries::default();
            for at in [
                UpdateEntry::Transition,
                UpdateEntry::Sample,
                UpdateEntry::Publish,
            ] {
                entries.set(at, event);
            }
            handles.insert(address, entries);
            domains.push(Domain {
                body: Arc::default(),
                pending: Vec::new(),
                retained: Vec::new(),
                sampled: ClockSample::Idle,
                #[cfg(hotspot_jit)]
                edge: None,
                superseded: Default::default(),
            });
        }
        for (i, body) in plan.ff {
            watched[i] = true;
            let id = handles[&addr(i)]
                .entry(UpdateEntry::Transition)
                .unwrap()
                .id();
            if body.iter().any(Stmt::commits_in_active) && !schema.active_commits.contains(&addr(i))
            {
                schema.active_commits.push(addr(i));
            }
            if body
                .iter()
                .any(|stmt| stmt.may_halt(&schema.runtime_event_sites))
                && !schema.halt_domains.contains(&addr(i))
            {
                schema.halt_domains.push(addr(i));
            }
            Arc::get_mut(&mut domains[id].body).unwrap().extend(body);
        }
        for &(handle, signal) in &plan.sensed_signals {
            if watched[handle] {
                watched[signal] = true;
            }
        }
        // Do not resize two large state maps partway through adding
        // process and scheduler slots. Each process gets resume, status
        // and delay, plus wake, waiting and baseline when scheduled.
        let process_slots = 3 * plan.processes.len();
        let capacity = count - plan.bindings.len() + process_slots;
        #[cfg(hotspot_jit)]
        let (capacity, widths) = if _tiered
            && options.emit_triggers
            && options.scheduler != crate::SchedulerMode::Reference
        {
            let widths: Vec<_> = domains.iter().map(jit::shadow_widths).collect();
            let shadows = widths.iter().map(Vec::len).sum::<usize>();
            (capacity + process_slots + shadows, Some(widths))
        } else {
            (capacity, None)
        };
        // Only the owning instance has a state object.
        let variables = plan
            .variables
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !plan.bindings.contains_key(i))
            .map(|(i, info)| (addr(i), info));
        let mut design = RuntimeDesign::from_direct(design, lookup, variables, capacity)
            .map_err(|err| crate::CodegenError::message(err.to_string()))?;
        drop(plan.bindings);
        let mut write = |i| {
            let address = addr(i);
            schema.rtl_writes.insert(VarAtomBase::new(
                address,
                0,
                design.state_objects[&address].width - 1,
            ));
        };
        let mut rtl_accesses = crate::HashSet::default();
        let mut reads_time = false;
        let mut read = |input| match input {
            Input::Signal(i) => {
                rtl_accesses.insert(addr(i));
            }
            Input::Time => reads_time = true,
        };
        let has_callable = plan
            .processes
            .iter()
            .any(|p| p.kind == celox_design::ProcessKind::Callable);
        for stmt in &plan.comb {
            stmt.accesses(&mut read, &mut |i| {
                if matches!(stmt, Stmt::OnChange(_, _, Some(_)))
                    || (has_callable && matches!(stmt, Stmt::OnChange(..)))
                {
                    // The low phase can change a latch before the next
                    // sample. The testbench must settle both phases.
                    schema.persistent_comb_state.insert(addr(i));
                } else {
                    schema.comb_writes.insert(addr(i));
                }
                write(i);
            });
        }
        for domain in &domains {
            for stmt in domain.body.iter() {
                stmt.accesses(&mut read, &mut write);
                // Automatic call temporaries and induction variables are
                // recomputed within the clock edge. A state file must be
                // loadable by a backend that keeps them in registers.
                stmt.locals(&mut |local| {
                    schema.comb_writes.insert(addr(local));
                });
            }
        }
        for p in &plan.processes {
            if p.kind == celox_design::ProcessKind::Callable {
                continue;
            }
            for &(i, _) in p.waits.iter().flatten() {
                watched[i] = true;
            }
            for action in &p.actions {
                match action {
                    Action::Nonblocking(i, pos, _, e, delay, character, _) => {
                        if let Some(index) = character {
                            index.inputs(&mut read);
                        }
                        if let Sample::Dynamic(expr) = pos {
                            expr.inputs(&mut read);
                        }
                        if let Sample::Dynamic(expr) = delay {
                            expr.inputs(&mut read);
                        }
                        e.inputs(&mut read);
                        write(*i);
                    }
                    Action::NewEvent(i) => write(*i),
                    Action::Probe(i, e) | Action::Assign(i, e) | Action::Sample(i, e) => {
                        e.inputs(&mut read);
                        write(*i);
                    }
                    Action::Eval(e) => e.inputs(&mut read),
                    Action::Execute(s) | Action::ForceStore(s) => s.accesses(&mut read, &mut write),
                    Action::IfFalse(e, _) | Action::Pause(e, _) => e.inputs(&mut read),
                    Action::Emit(_, args) => args.iter().for_each(|e| e.inputs(&mut read)),
                    _ => {}
                }
            }
        }
        // Expression inputs alone do not expose writes inside a call. A
        // level wait on one of these slots must be checked after #0 too.
        for &slot in &plan.call_writes {
            write(slot);
        }
        rtl_accesses.extend(schema.rtl_writes.iter().map(|atom| atom.id));

        for (process, p) in plan.processes.iter().enumerate() {
            #[cfg(hotspot_jit)]
            if let Some(map) = &mut projection {
                map.suspensions.push(Suspension::collect(p));
            }
            for (site, terms) in p.waits.iter().enumerate() {
                let mut named = Vec::new();
                let mut gates = Vec::new();
                if let Some(frame) = &p.frame {
                    named.extend(
                        frame
                            .named
                            .iter()
                            .filter_map(|&(s, i)| (s == site).then_some(i)),
                    );
                    for &(s, i, signal) in &frame.gates {
                        if s == site {
                            gates.resize(terms.len(), None);
                            // A module signal has one gate for every writer.
                            // An automatic gate must instead be sampled in
                            // the frame of the individual waiting activation.
                            let shared = |v| {
                                !frame.locals.iter().any(|(id, _)| *id == v)
                                    && !frame.private.contains(&v)
                            };
                            let counters = (shared(signal) && shared(terms[i].0)).then(|| {
                                celox_design::GateCounters {
                                    gated: design.allocate_testbench_slot(
                                        celox_design::EVENT_COUNTER_WIDTH,
                                        false,
                                    ),
                                    all: design.allocate_testbench_slot(
                                        celox_design::EVENT_COUNTER_WIDTH,
                                        false,
                                    ),
                                }
                            });
                            gates[i] = Some(celox_design::WaitGate {
                                signal: addr(signal),
                                // Expression probes are evaluated after writes settle.
                                at_write: !frame.private.contains(&signal)
                                    && !frame.private.contains(&terms[i].0)
                                    && !named.contains(&i),
                                counters,
                            });
                        }
                    }
                }
                schema.wait_sites.push(celox_design::WaitSite {
                    sampled: false,
                    process,
                    terms: terms.iter().map(|&(i, kind)| (addr(i), kind)).collect(),
                    gates,
                    named,
                });
            }
            let resume_count = p.continuations().count() + p.loop_entries().count();
            let width = if resume_count > usize::from(u16::MAX) + 1 {
                32
            } else {
                celox_design::PROCESS_RESUME_WIDTH
            };
            let mut slot = |name, width| design.allocate_process_slot(process, name, width);
            schema.processes.push(ProcessSlots {
                kind: p.kind,
                requires_timed_simulation: p.frame.is_some()
                    || p.kind == celox_design::ProcessKind::Final
                    || p.arms_before_initial,
                const_delays: p.frame.is_none()
                    && !p.actions.iter().any(|a| {
                        matches!(
                            a,
                            Action::Pause(..)
                                | Action::Delay(0)
                                | Action::DeferActive
                                | Action::AssertionRegion { .. }
                        )
                    }),
                program: None,
                assertion: p.assertion,
                resume: slot("resume", width),
                status: slot("status", celox_design::PROCESS_STATUS_WIDTH),
                delay: slot("delay", celox_design::PROCESS_DELAY_WIDTH),
                call_top: None,
                deadline: p.deadline.map(addr),
            });
            if let Some(first) = p.program {
                schema.processes[process].program = Some(schema.processes[first].status);
            }
            schema.process_origins.push(p.origin.clone());
            schema.process_frames.push(p.frame.as_ref().map(|frame| {
                for request in &frame.requests {
                    let mut site = request.map(addr);
                    site.process = celox_design::SiteProcess::own(process);
                    // Direct process state lives on the root instance. Requests
                    // with no explicit home use the executing process's scope.
                    use celox_design::{FormatScope, HostRequestKind};
                    if matches!(
                        site.kind,
                        HostRequestKind::FileIo
                            | HostRequestKind::Format
                            | HostRequestKind::Scan
                            | HostRequestKind::Vcd
                            | HostRequestKind::Sdf
                    ) && site.home.is_none()
                        && let Some(instance) = &p.origin.scope
                    {
                        match &site.scope {
                            Some(FormatScope::Absolute(_)) => (),
                            Some(FormatScope::Relative(path)) => {
                                site.scope =
                                    Some(FormatScope::Absolute(format!("{instance}.{path}")))
                            }
                            None => site.scope = Some(FormatScope::Absolute(instance.clone())),
                        }
                    }
                    // Hide the synthetic root only in user-visible %m output.
                    // VCD and SDF use the full internal path to find their owner.
                    if matches!(site.kind, HostRequestKind::Format | HostRequestKind::FileIo)
                        && let Some(prefix) = &hidden_prefix
                        && let Some(FormatScope::Absolute(path)) = &mut site.scope
                        && path.starts_with(prefix)
                    {
                        path.drain(..prefix.len());
                    }
                    schema.host_request_sites.push(site);
                }
                let entries = p.continuations().collect::<Vec<_>>();

                let mut event_probes = Vec::new();
                for (pc, action) in p.actions.iter().enumerate() {
                    if let Action::Probe(i, e) = action {
                        let mut inputs = Vec::new();
                        e.reads(&mut |v| inputs.push(addr(v)));
                        event_probes.push(celox_design::ProcessEventProbe {
                            result: addr(*i),
                            resume: entries.partition_point(|&entry| entry <= pc) as u32,
                            inputs,
                            scratch: Vec::new(),
                        });
                    }
                }
                let random = slot("random", 33);
                #[cfg(hotspot_jit)]
                if let Some(map) = &mut projection {
                    map.random
                        .insert(process, (random, frame.signed_random.map(addr)));
                }
                let slots = &schema.processes[process];
                let private = frame
                    .private
                    .iter()
                    .copied()
                    .map(addr)
                    .chain([random, slots.resume, slots.status, slots.delay])
                    .collect();
                celox_design::ProcessFrame {
                    private,
                    random,
                    seed: frame.seed,
                    locals: frame.locals.iter().map(|(id, _)| addr(*id)).collect(),
                    resume_count,
                    call_returns: entries
                        .iter()
                        .enumerate()
                        .filter_map(|(index, &pc)| {
                            let Action::EnterCall(references) = &p.actions[pc.checked_sub(1)?]
                            else {
                                return None;
                            };
                            Some(celox_design::CallReturn {
                                resume: u32::try_from(index).ok()?,
                                references: references.clone(),
                            })
                        })
                        .collect(),
                    starts_with_event_wait: p.arms_before_initial
                        || matches!(p.actions.first(), Some(Action::Wait(_))),
                    event_probes,
                }
            }));
            schema.process_call_resumes.push(Vec::new());
        }
        if reads_time || schema.runtime_event_sites.iter().any(|s| s.timestamp_arg) {
            schema
                .time_slots
                .push(design.allocate_testbench_slot(celox_design::TIME_SLOT_WIDTH, false));
        }
        let mut staging = vec![Vec::new(); plan.processes.len()];
        for (process, p) in plan.processes.iter().enumerate() {
            for (pc, action) in p.actions.iter().enumerate() {
                let Action::Nonblocking(dest, ref pos, width, _, ref time, ref character, drive) =
                    *action
                else {
                    continue;
                };
                use celox_frontend_core::process::NBA_POSITION_WIDTH;
                let (lsb, position) = match pos {
                    Sample::Fixed(lsb) => (*lsb, None),
                    Sample::Dynamic(_) => (
                        0,
                        Some(celox_design::NbaPosition {
                            offset: design.allocate_testbench_slot(NBA_POSITION_WIDTH, false),
                            width: design.allocate_testbench_slot(NBA_POSITION_WIDTH, false),
                        }),
                    ),
                };
                let (delay, delay_slot) = match time {
                    Sample::Fixed(ticks) => (*ticks, None),
                    Sample::Dynamic(_) => (
                        0,
                        Some(
                            design
                                .allocate_testbench_slot(celox_design::PROCESS_DELAY_WIDTH, false),
                        ),
                    ),
                };
                let target = addr(dest);
                let string_index = character
                    .as_ref()
                    .map(|index| design.allocate_testbench_logic_slot(index.width));
                let metadata = &design.state_objects[&target];
                let value = if string_index.is_none()
                    && metadata.value_kind == celox_design::ValueKind::StrRef
                    && metadata.width == width
                {
                    design.allocate_testbench_copy(target)
                } else if metadata.is_4state {
                    design.allocate_testbench_logic_slot(width)
                } else {
                    design.allocate_testbench_slot(width, false)
                };
                let pending = inline[dest].then(|| design.allocate_testbench_slot(1, false));
                staging[process].push((pc, schema.nba_sites.len()));
                schema.nba_sites.push(celox_design::NbaSite {
                    process,
                    target,
                    lsb,
                    width,
                    value,
                    delay,
                    delay_slot,
                    string_index,
                    position,
                    pending,
                    unit: false,
                    re_nba: drive.is_some(),
                });
            }
        }
        let loop_counts = frame::bind(
            &mut design,
            &mut schema,
            &plan.processes,
            &addresses,
            &staging,
        );
        let initial_waits = if options.four_state {
            observer::initial_waits(&plan.processes, &addresses, &mut design, &mut schema)
        } else {
            None
        };
        let observation = observer::declare(
            &plan.comb,
            &domains,
            &plan.processes,
            &watched,
            &addresses,
            &mut design,
            &mut schema,
        );
        let bindings = testbench::bind(
            &plan.processes,
            &plan.testbench_locals,
            &schema,
            &mut design,
            &addresses,
            options.four_state,
        );
        // Host assertions, displays and assignments read these signals
        // through expression kernels, outside the RTL access walk.
        for (_, expr) in &bindings.expressions {
            expr.reads(&mut |i| {
                schema.testbench_read_roots.insert(addresses[i]);
            });
        }
        #[cfg(hotspot_jit)]
        let jit = _tiered.then(|| {
            let mut source = jit::Source::reserve(
                &mut design,
                &mut schema,
                &addresses,
                &domains,
                widths,
                projection.is_some(),
                #[cfg(target_arch = "x86_64")]
                plan.comb.len(),
                options,
            );
            source.gates.clone_from(&observation.sensitivity);
            for (&index, ranges) in &observation.slices {
                source
                    .slices
                    .entry(addresses[index])
                    .or_default()
                    .extend_from_slice(ranges);
            }
            for (_, watch) in &observation.counters {
                if watch.counters().next().is_some() {
                    source.watches.insert(
                        watch.signal,
                        celox_frontend_core::watch::WatchCode::new(
                            watch,
                            options.four_state,
                            jit::stable,
                        ),
                    );
                }
            }
            for (index, process) in plan.processes.iter().enumerate() {
                if let Some(&count) = loop_counts.get(&index) {
                    source.counters.insert(index, count);
                } else if process.loop_entries().next().is_some()
                    || (process.repeats
                        && !matches!(
                            process.actions.first(),
                            Some(Action::Wait(_) | Action::Delay(_))
                        ))
                {
                    let counter = design.allocate_testbench_slot(16, false);
                    // Reset at every entry. This scratch slot is not part of
                    // the state required to load a portable checkpoint.
                    schema.comb_writes.insert(counter);
                    source.counters.insert(index, counter);
                }
            }
            source
        });
        if options.optimize_options.settle_partition() == crate::SettlePartition::Always
            && !plan.comb.is_empty()
        {
            // Direct execution uses each driver as its scheduling unit.
            // Give host writes the same per-driver activity map as the
            // interpreter, including overwrites of a driven destination.
            let mut by_slot = vec![Vec::new(); addresses.len()];
            for (index, stmt) in plan.comb.iter().enumerate() {
                let mut slots = Vec::new();
                stmt.visit(&mut |i| slots.push(i), &mut |i| {
                    by_slot[i].push(index as u32)
                });
                for i in slots {
                    by_slot[i].push(index as u32);
                }
            }
            let marks = by_slot
                .into_iter()
                .enumerate()
                .filter_map(|(i, mut readers)| {
                    readers.dedup();
                    (!readers.is_empty()).then(|| (addr(i), readers))
                })
                .collect();
            let count = plan.comb.len();
            let width = celox_design::settle_flag_count(count, 0) * 8;
            let flags = design.allocate_testbench_slot(width, false);
            design.name_frame_slot(flags, "$settle.flags".to_owned());
            let mut initial = design.take_initial_state();
            initial.push(InitialStateValue {
                address: flags,
                data: celox_design::InitialStateData::Packed {
                    value: BigUint::from_bytes_le(&vec![1; count]),
                    mask: BigUint::default(),
                    written_mask: low_mask(width),
                },
            });
            design.restore_initial_state(initial);
            schema.comb_writes.insert(flags);
            schema.settle_partitions = Some(celox_design::SettlePartitions {
                flags,
                partitions: count.try_into().expect("direct driver count fits u32"),
                marks,
                read_bits: Vec::new(),
                waits: 0,
                copies: Vec::new(),
                profile: false,
            });
        }
        let runtime = RuntimeProgram {
            design,
            runtime_schema: schema,
            rtl_accesses,
            testbench: bindings
                .program
                .map(|program| program.with_random_seed_option(plan.testbench_random_seed)),
            activation_sites: Vec::new(),
            scheduler_plan: None,
            direct_comb_deferrals,
        };
        let mode = if record_waveforms {
            MemoryLayoutMode::Packed
        } else {
            MemoryLayoutMode::ElementStrided
        };
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
        let scratch = if _tiered && options.tier_promotion != crate::TierPromotion::Never {
            crate::backend::hotspot::SCRATCH_BYTES
        } else {
            0
        };
        #[cfg(not(all(hotspot_jit, target_arch = "x86_64")))]
        let scratch = 0;
        let mut layout = MemoryLayout::build_with_bounded_scratch(
            &Storage(&runtime),
            options.four_state,
            mode,
            scratch,
            i32::MAX as usize,
            record_waveforms,
        );
        layout.settle = crate::settle::runtime_layout(&runtime.runtime_schema, &layout);
        // The direct tier knows its maximum scratch space before initializing
        // the state image. Reserve it here to avoid moving the whole image
        // when the tiered backend takes ownership. The JIT exposes the
        // extra words only when the worker starts.
        #[cfg(hotspot_jit)]
        let spare_words = if _tiered
            && options.tier_promotion != crate::TierPromotion::Never
            && layout.embedded_scratch().is_none()
        {
            crate::backend::hotspot::SCRATCH_BYTES / 8
        } else {
            0
        };
        #[cfg(not(hotspot_jit))]
        let spare_words = 0;
        let mut backend = Self::allocate(
            layout,
            &runtime,
            options,
            Functions::default(),
            handles,
            runtime.design.events.ordered_events.clone(),
            spare_words,
        )?;
        let schema = &runtime.runtime_schema;
        let mut calls = bindings.calls.into_iter();
        let mut kernels: Vec<_> = plan
            .processes
            .into_iter()
            .zip(&schema.processes)
            .zip(staging)
            .enumerate()
            .map(|(index, ((mut process, slots), values))| {
                // The bound action stream is immutable throughout execution.
                process.actions.shrink_to_fit();
                let (continuations, waits) = if process.kind == celox_design::ProcessKind::Callable
                {
                    let table = calls.next().expect("bound callable");
                    (table.pcs, table.waits)
                } else {
                    (process.continuations().collect(), 0)
                };
                Kernel {
                    signed_random: process
                        .frame
                        .as_ref()
                        .and_then(|f| f.signed_random)
                        .map(|i| backend.resolve_signal(&addresses[i])),
                    #[cfg(hotspot_jit)]
                    random_slot: schema.process_frames[index].as_ref().map(|f| f.random),
                    random: schema.process_frames[index]
                        .as_ref()
                        .map(|f| (backend.resolve_signal(&f.random), f.seed)),
                    loop_entries: process.loop_entries().collect(),
                    loop_count: loop_counts.get(&index).map(|a| backend.resolve_signal(a)),
                    continuations,
                    waits,
                    nonblocking: values
                        .into_iter()
                        .enumerate()
                        .map(|(site, (pc, index))| {
                            let slots = schema.nba_sites[index].map(|a| backend.resolve_signal(&a));
                            (
                                pc,
                                Nba {
                                    site,
                                    value: slots.value,
                                    pending: slots.pending,
                                    string_index: slots.string_index,
                                    position: slots.position,
                                    delay: slots.delay_slot,
                                },
                            )
                        })
                        .collect(),
                    process,
                    resume: backend.resolve_signal(&slots.resume),
                    delay: backend.resolve_signal(&slots.delay),
                    status: backend.resolve_signal(&slots.status),
                }
            })
            .collect();
        #[cfg(hotspot_jit)]
        if let Some(map) = projection
            && let Some(tb) = &runtime.testbench
        {
            map.testbench = tb
                .kernels()
                .iter()
                .map(|k| {
                    use celox_frontend_veryl::direct::{Dispatch, InitialId, ResumeId};
                    let kernel = &kernels[k.entry];
                    Dispatch {
                        id: InitialId(k.entry),
                        resume: kernel
                            .continuations
                            .iter()
                            .enumerate()
                            .skip(1)
                            .take(kernel.waits)
                            .map(|(id, &pc)| {
                                (
                                    pc,
                                    ResumeId(id.try_into().expect("checked callable length")),
                                )
                            })
                            .collect(),
                    }
                })
                .collect();
        }
        // The layout records the declared type even in a two-state
        // simulation. Direct dependencies and lane copies address the
        // physical image. Counting an absent mask plane would also
        // subscribe a driver to changes in the following object.
        let signals: Vec<_> = (0..count)
            .map(|i| {
                let mut signal = backend.resolve_signal(&addr(i));
                signal.is_4state &= backend.four_state;
                signal
            })
            .collect();
        let observer = Arc::new(observation.resolve(&backend, &signals));
        for stmt in &mut plan.comb {
            comb_cache::pack(stmt, &signals, |dest| observer.observed(dest));
            vector::combine(stmt, &signals);
        }
        let cache = comb_cache::Cache::new(
            &plan.comb,
            &plan.feedback,
            &signals,
            comb_cache::Drivers {
                kernels: &kernels,
                observer: &observer,
                functions: &plan.functions,
                sites: &schema.runtime_event_sites,
            },
            &backend,
            &domains,
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            jit.as_ref(),
        );
        let nba_forces = plan
            .forces
            .iter()
            .map(|f| {
                (
                    backend.resolve_signal(&addr(f.target)),
                    (signals[f.enable], signals[f.value]),
                )
            })
            .collect();
        #[cfg(hotspot_jit)]
        let runtime = if _tiered {
            let mut runtime = runtime;
            jit::bind_static_frames(&mut runtime.runtime_schema, &kernels);
            runtime
        } else {
            runtime
        };
        // The schema now owns the bound requests and slots. Keep the
        // frame marker for driver eligibility, without retaining a second
        // copy of each local's source name and request operands.
        for kernel in &mut kernels {
            if let Some(frame) = &mut kernel.process.frame {
                frame.locals = Vec::new();
                frame.private = Vec::new();
                frame.requests = Vec::new();
            }
        }
        let schema = &runtime.runtime_schema;
        let startup_statuses: Vec<SignalSlot> = kernels
            .iter()
            .zip(&schema.processes)
            .filter(|(kernel, slots)| {
                let starts_at_time_zero = matches!(
                    slots.kind,
                    celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Regular
                ) && slots.program.is_none();
                // A Regular process whose very first action is an immediate wait
                // on signals outside `comb_writes` (e.g. `initial begin @(posedge clk); ... end`)
                // or a constant positive delay (e.g. `always #5 clk = ~clk;`)
                // neither reads nor writes state before suspending and cannot
                // miss a time-zero `always_comb`/`always_latch` transition.
                let defers_before_state_access = slots.kind == celox_design::ProcessKind::Regular
                    && match kernel.process.actions.first() {
                        Some(Action::Wait(site)) => {
                            kernel.process.waits.get(*site).is_some_and(|terms| {
                                terms
                                    .iter()
                                    .all(|&(i, _)| !schema.comb_writes.contains(&addr(i)))
                            })
                        }
                        Some(Action::Delay(amount)) => *amount > 0,
                        _ => false,
                    };
                starts_at_time_zero && !defers_before_state_access
            })
            .map(|(kernel, _)| kernel.status)
            .collect();
        let after_initials = if !startup_statuses.is_empty() && !plan.after_initials.is_empty() {
            let targets: crate::HashSet<usize> = plan.after_initials.into_iter().collect();
            let flags: Vec<bool> = plan
                .comb
                .iter()
                .map(|stmt| {
                    let mut gated = matches!(
                        stmt,
                        Stmt::OnChange(_, _, Some(base)) if targets.contains(base)
                    );
                    if !gated {
                        stmt.visit(&mut |_| {}, &mut |i| gated |= targets.contains(&i));
                    }
                    gated
                })
                .collect();
            if flags.iter().any(|&gated| gated) {
                flags
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        backend.direct = Some(Box::new(Program {
            nba_forces,
            #[cfg(hotspot_jit)]
            jit,
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            transitions: None,
            functions: Arc::new(plan.functions),
            observer,
            cache,
            signals: Arc::new(signals),
            startup: plan.startup,
            initial_waits: initial_waits.map(|w| Box::new(w.resolve(&backend))),
            #[cfg(hotspot_jit)]
            comb_warmup: jit::comb_warmup(plan.comb.len()),
            comb: Arc::new(plan.comb),
            startup_statuses,
            after_initials,
            startup_released: false,
            reactive_comb: plan.reactive_comb,
            feedback: plan.feedback,
            domains,
            kernels: Arc::new(kernels),
            expressions: Arc::new(
                bindings
                    .expressions
                    .into_iter()
                    .map(|(result, expr)| (backend.resolve_signal(&result), expr))
                    .collect(),
            ),
            sites: schema
                .runtime_event_sites
                .iter()
                .map(|s| (s.kind, s.timestamp_arg, s.deferred.is_some()))
                .collect(),
            time: schema.time_slots.first().map(|t| backend.resolve_signal(t)),
        }));
        if let Some(program) = backend.direct.as_deref_mut() {
            comb_cache::Cache::bind_writes(program);
        }
        Ok((backend, runtime))
    }
}

type Exec<T = ()> = Result<T, SimulatorErrorCode>;

#[derive(Clone)]
struct Write {
    dest: usize,
    offset: usize,
    width: usize,
    value: SampledValue,
}

/// Staged arguments, automatic locals and copy-outs share a buffer.
/// Frames hold indices, so nested calls can grow it without moving a
/// live reference. Publishing consumes each staged value in source order.
pub(super) struct CallValue {
    slot: usize,
    value: SampledValue,
}

/// Keep a scalar RHS inline through concatenation staging and NBA publication.
#[derive(Clone, PartialEq)]
enum SampledValue {
    #[cfg(target_endian = "little")]
    Word(u64, u64),
    Wide(SIRValue),
}

#[cfg(all(test, target_endian = "little"))]
#[test]
fn direct_case_matching_does_not_truncate_wide_operands() {
    use SampledValue::{Wide, Word};
    let value = Word(1, 1);
    let wide = |bits: BigUint, mask: BigUint| Wide(SIRValue::new_four_state(bits, mask));
    let low = wide(1u8.into(), 1u8.into());
    assert!(value.same_bits(&low) && low.same_bits(&value));
    let hi = (BigUint::from(1u8) << 64usize) | BigUint::from(1u8);
    assert!(!value.same_bits(&wide(hi.clone(), 1u8.into())));
    assert!(!wide(1u8.into(), hi).same_bits(&value));
    assert!(!value.same_bits(&Word(1, 0)));
    assert!(!value.same_bits(&Word(0, 1)));
}

impl SampledValue {
    // A case label can call a function, mutate the selector, or use a
    // wider representation. Compare exact values without resampling.
    fn same_bits(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Wide(a), Self::Wide(b)) => a == b,
            #[cfg(target_endian = "little")]
            (Self::Word(a, am), Self::Word(b, bm)) => a == b && am == bm,
            #[cfg(target_endian = "little")]
            (Self::Word(a, am), Self::Wide(b)) | (Self::Wide(b), Self::Word(a, am)) => {
                b.payload.to_u64() == Some(*a) && b.mask.to_u64() == Some(*am)
            }
        }
    }

    fn into_value(self) -> SIRValue {
        match self {
            #[cfg(target_endian = "little")]
            Self::Word(bits, mask) => SIRValue::new_four_state(bits, mask),
            Self::Wide(value) => value,
        }
    }

    // The selected field fits in one packed object or one strided
    // element. Keep the original mask-plane distance and update only
    // the overlapping bytes, even for a non-byte-aligned wide field.
    fn write_field(&self, mem: &mut [u8], bit: usize, width: usize, plane: Option<usize>) {
        let mut word = |at: usize, w: usize, data: u64, mask: u64| {
            let mut write = |base: usize, bits: u64| {
                let start = base + at / 8;
                let end = base + (at + w).div_ceil(8);
                pack_u64(&mut mem[start..end], at % 8, w, bits);
            };
            if let Some(distance) = plane {
                write(0, data);
                write(distance, mask);
            } else {
                write(0, data & !mask);
            }
        };
        match self {
            #[cfg(target_endian = "little")]
            Self::Word(data, mask) => {
                word(bit, width.min(64), *data, *mask);
                for start in (64..width).step_by(64) {
                    word(bit + start, 64.min(width - start), 0, 0);
                }
            }
            Self::Wide(value) => {
                let mut data = value.payload.iter_u64_digits();
                let mut mask = value.mask.iter_u64_digits();
                for start in (0..width).step_by(64) {
                    word(
                        bit + start,
                        64.min(width - start),
                        data.next().unwrap_or(0),
                        mask.next().unwrap_or(0),
                    );
                }
            }
        }
    }
}

/// Intersection of the selected interval with the object. Both ends can
/// be outside the object. A signed negative base skips low bits of the part.
#[derive(Clone, Copy)]
struct Window {
    object: usize,
    part: usize,
    width: usize,
}

#[derive(Clone)]
enum Reference {
    Slot(usize),
    Cell(std::rc::Rc<containers::Cell>),
    Row(std::rc::Rc<containers::Row>),
    Element {
        array: usize,
        window: Option<Window>,
    },
    Property {
        owner: u32,
        field: celox_frontend_core::direct::Field,
        counter: Option<usize>,
    },
}

struct Eval<'a> {
    index_values: Vec<Option<SIRValue>>,
    fixed_source: Option<SIRValue>,
    sites: &'a [(RuntimeEventKind, bool, bool)],
    depth: usize,
    references: Vec<(usize, Reference)>,
    functions: &'a HashMap<usize, celox_frontend_core::direct::Function>,
    backend: &'a mut InterpBackend,
    signals: &'a [SignalSlot],
    observer: &'a Observer,
    time: Option<SignalSlot>,
    // A clocked function observes its own stores, including while resolving
    // copy-out destinations. Other processes still sample the old image.
    working: Option<HashMap<usize, SIRValue>>,
    random: Option<(SignalSlot, u32)>,
    signed_random: Option<SignalSlot>,
}

// Locate one narrow field without gathering a whole bus or memory.
// A strided element keeps the mask-plane distance of its parent array.
#[inline(always)]
fn locate_lane(signal: SignalSlot, bit: usize, width: usize) -> Option<(SignalSlot, usize, usize)> {
    if width > 64 {
        return None;
    }
    locate_field(signal, bit, width)
}

#[inline]
fn locate_field(
    mut signal: SignalSlot,
    bit: usize,
    width: usize,
) -> Option<(SignalSlot, usize, usize)> {
    if width == 0 {
        return None;
    }
    if bit.checked_add(width)? > signal.width {
        return None;
    }
    let Some(layout) = signal.array_layout else {
        return Some((signal, bit, get_byte_size(signal.width)));
    };
    let element = bit / layout.element_width;
    let within = bit % layout.element_width;
    if element >= layout.element_count || within + width > layout.element_width {
        return None;
    }
    signal.offset += element * layout.element_stride;
    signal.array_layout = None;
    signal.width = layout.element_width;
    Some((signal, within, layout.plane_size))
}

#[inline(always)]
pub(super) fn read_lane(
    backend: &InterpBackend,
    signal: SignalSlot,
    bit: usize,
    width: usize,
) -> Option<(u64, u64)> {
    let (signal, offset, plane) = locate_lane(signal, bit, width)?;
    let image = backend.memory.as_slice();
    let read = |base: usize| read_lane_plane(image, base + offset / 8, offset % 8, width);
    let data = read(signal.offset);
    let mask = if backend.four_state && signal.is_4state {
        read(signal.offset + plane)
    } else {
        0
    };
    Some((data, mask))
}

// Every narrow lane spans at most two aligned storage words.
#[inline(always)]
fn read_lane_plane(image: &[u64], byte: usize, bit: usize, width: usize) -> u64 {
    let shift = byte % 8 * 8 + bit;
    let mut bits = u64::from_le(image[byte / 8]) >> shift;
    if shift + width > 64 {
        bits |= u64::from_le(image[byte / 8 + 1]) << (64 - shift);
    }
    bits & narrow_mask(width)
}

impl Eval<'_> {
    fn reference(&self, slot: usize) -> Reference {
        self.references
            .iter()
            .rev()
            .find_map(|(formal, actual)| (*formal == slot).then(|| actual.clone()))
            .unwrap_or(Reference::Slot(slot))
    }

    fn capture_reference(&mut self, place: &Expr) -> Exec<Reference> {
        match &place.op {
            Op::Read(i) => Ok(self.reference(*i)),
            Op::Container(
                celox_frontend_core::direct::ContainerMethod::Reference,
                layout,
                args,
            ) => self.bound_cell(place.width, *layout, args),
            Op::Container(
                celox_frontend_core::direct::ContainerMethod::Element { fixed_row },
                layout,
                args,
            ) => self.capture_element(place.width, *layout, *fixed_row, args),
            Op::Slice(base, _) | Op::Select(base, _) => {
                let Op::Read(array) = base.op else {
                    return Err(SimulatorErrorCode::InternalError);
                };
                let window = match &place.op {
                    Op::Slice(_, index) => self.window(index, base.width, place.width)?,
                    Op::Select(_, start) => Some(Window {
                        object: *start,
                        part: 0,
                        width: place.width,
                    }),
                    _ => unreachable!(),
                };
                Ok(Reference::Element { array, window })
            }
            Op::Checked(site, test, inner) => {
                if !self.test(test)? {
                    self.emit(*site, &[])?;
                }
                self.capture_reference(inner)
            }
            Op::Object(method, args) => {
                let celox_frontend_core::direct::ObjectMethod::Load(field) = &**method else {
                    return Err(SimulatorErrorCode::InternalError);
                };
                let owner = objects::known(&self.expr(&args[0])?);
                let counter = args.get(1).and_then(|e| match e.op {
                    Op::Read(i) => Some(i),
                    _ => None,
                });
                Ok(Reference::Property {
                    owner,
                    field: *field,
                    counter,
                })
            }
            _ => Err(SimulatorErrorCode::InternalError),
        }
    }

    fn store(&mut self, i: usize, value: SIRValue) {
        self.store_reference(self.reference(i), value)
    }
    fn store_reference(&mut self, reference: Reference, value: SIRValue) {
        self.write_reference(reference, value, true);
    }

    fn write_reference(&mut self, reference: Reference, value: SIRValue, notify: bool) {
        let i = match reference {
            Reference::Slot(i) if !notify => return self.store_signal(self.signals[i], value),
            Reference::Slot(i) => i,
            Reference::Cell(cell) => return self.write_cell(&cell, value, notify),
            Reference::Row(row) => return self.write_row(&row, value, notify),
            Reference::Element { array, window } => {
                if let Some(w) = window {
                    self.apply(Write {
                        dest: array,
                        offset: w.object,
                        width: w.width,
                        value: SampledValue::Wide(SIRValue::new_four_state(
                            value.payload >> w.part,
                            value.mask >> w.part,
                        )),
                    });
                }
                return;
            }
            Reference::Property {
                owner,
                field,
                counter,
            } => {
                self.store_field(owner, &field, &value);
                if notify && let Some(i) = counter {
                    self.bump_property(i);
                }
                return;
            }
        };
        let before = self.observer.before(self.backend, i, self.signals[i]);
        self.store_signal(self.signals[i], value);
        self.observer
            .after(self.backend, i, self.signals[i], before);
    }

    fn store_signal(&mut self, signal: SignalSlot, value: SIRValue) {
        #[cfg(target_endian = "little")]
        if signal.width <= 64
            && value.mask.is_zero()
            && let Some(word) = value.payload.to_u64()
        {
            self.backend.set(signal, word);
            return;
        }
        let mask = low_mask(signal.width);
        let mut payload = value.payload & &mask;
        if !signal.is_4state || !self.backend.four_state {
            payload &= &mask ^ (&value.mask & &mask);
        }
        self.backend
            .set_four_state(signal, payload, value.mask & mask);
    }

    fn window(&mut self, lsb: &Expr, object: usize, width: usize) -> Exec<Option<Window>> {
        self.operand_window(lsb, object, width, self.backend.four_state)
    }

    // A missing bit used as an index makes the whole selection unknown.
    // The enclosing operand decides when to convert that result to zero.
    fn operand_window(
        &mut self,
        lsb: &Expr,
        object: usize,
        width: usize,
        keep_unknown: bool,
    ) -> Exec<Option<Window>> {
        // Static part positions use 128-bit signed coordinates even for
        // small registers. Borrow the literal instead of materializing it.
        if let Op::Const(value, mask) = &lsb.op
            && mask.is_zero()
            && (!lsb.signed || !value.bit(lsb.width as u64 - 1))
        {
            return Ok(value.to_usize().filter(|&i| i < object).map(|i| Window {
                object: i,
                part: 0,
                width: width.min(object - i),
            }));
        }
        #[cfg(target_endian = "little")]
        if let Some(n) = self.position_word(lsb)
            && (!lsb.signed || n >> (lsb.width - 1) == 0)
        {
            return Ok(usize::try_from(n)
                .ok()
                .filter(|&i| i < object)
                .map(|i| Window {
                    object: i,
                    part: 0,
                    width: width.min(object - i),
                }));
        }
        let index = self.operand(lsb, keep_unknown)?;
        if !index.mask.is_zero() {
            return Ok(None);
        }
        if lsb.signed && index.payload.bit(lsb.width as u64 - 1) {
            let skip = (low_mask(lsb.width) - index.payload + 1u8).to_usize();
            Ok(skip.filter(|&skip| skip < width).map(|part| Window {
                object: 0,
                part,
                width: object.min(width - part),
            }))
        } else {
            Ok(index
                .payload
                .to_usize()
                .filter(|&i| i < object)
                .map(|i| Window {
                    object: i,
                    part: 0,
                    width: width.min(object - i),
                }))
        }
    }

    fn selected(
        value: Option<SIRValue>,
        window: Option<Window>,
        width: usize,
        four_state: bool,
    ) -> SIRValue {
        let mut result = SIRValue::new(0u8);
        let mut missing = if four_state {
            low_mask(width)
        } else {
            BigUint::zero()
        };
        if let (Some(value), Some(window)) = (value, window) {
            let lanes = low_mask(window.width);
            result.payload = ((value.payload >> window.object) & &lanes) << window.part;
            result.mask = ((value.mask >> window.object) & &lanes) << window.part;
            if four_state {
                missing ^= lanes << window.part;
            }
        }
        result.payload |= &missing;
        result.mask |= missing;
        result
    }

    #[cfg(target_endian = "little")]
    fn sample_word(&self, rhs: &Expr) -> Option<(u64, u64)> {
        if self.backend.four_state
            && let Some(value) = self.scalar(rhs)
        {
            return Some(value);
        }
        self.word(rhs).map(|bits| (bits, 0))
    }

    fn sample_value(&mut self, rhs: &Expr, skip: usize) -> Exec<SampledValue> {
        if skip == 0
            && let Op::Invoke(call) = &rhs.op
        {
            return self.invoke(call);
        }
        #[cfg(target_endian = "little")]
        if let Some((bits, mask)) = self.sample_word(rhs) {
            // A signed part select below bit zero clips both planes.
            return Ok(if skip >= 64 {
                SampledValue::Word(0, 0)
            } else {
                SampledValue::Word(bits >> skip, mask >> skip)
            });
        }
        let mut value = self.expr_general(rhs, self.backend.four_state)?;
        if skip != 0 {
            value.payload >>= skip;
            value.mask >>= skip;
        }
        Ok(SampledValue::Wide(value))
    }

    fn slice_write(
        &mut self,
        dest: usize,
        lsb: &Expr,
        width: usize,
        rhs: &Expr,
    ) -> Exec<Option<Write>> {
        let Some(w) = self.window(lsb, self.signals[dest].width, width)? else {
            return Ok(None);
        };
        Ok(Some(Write {
            dest,
            offset: w.object,
            width: w.width,
            value: self.sample_value(rhs, w.part)?,
        }))
    }

    fn read(&mut self, i: usize) -> SIRValue {
        self.read_reference(&self.reference(i), self.signals[i].width)
    }
    fn read_reference(&mut self, reference: &Reference, width: usize) -> SIRValue {
        let i = match *reference {
            Reference::Slot(i) => i,
            Reference::Property { owner, field, .. } => return self.load_field(owner, &field),
            Reference::Cell(ref cell) => return self.load_field(cell.id, &cell.field),
            Reference::Row(ref row) => return self.read_row(row),
            Reference::Element { array, window } => {
                let value = window.map(|_| self.read(array));
                return Self::selected(value, window, width, self.backend.four_state);
            }
        };
        if let Some(value) = self.working.as_ref().and_then(|slots| slots.get(&i)) {
            return value.clone();
        }
        let (data, mask) = self.backend.get_four_state(self.signals[i]);
        SIRValue::new_four_state(data, mask)
    }

    fn merged(&mut self, write: Write) -> SIRValue {
        let Write {
            dest,
            offset,
            width,
            value,
        } = write;
        let value = value.into_value();
        let signal = self.signals[dest];
        if width == signal.width {
            return value;
        }
        // Merge at publication so consecutive NBAs to the same register
        // preserve all lanes, including those written earlier in the slot.
        Self::merge_bits(self.read(dest), signal.width, offset, width, value)
    }

    fn merge_bits(
        old: SIRValue,
        total: usize,
        offset: usize,
        width: usize,
        value: SIRValue,
    ) -> SIRValue {
        let lanes = low_mask(width);
        let keep = low_mask(total) ^ (&lanes << offset);
        SIRValue::new_four_state(
            (old.payload & &keep) | ((value.payload & &lanes) << offset),
            (old.mask & keep) | ((value.mask & lanes) << offset),
        )
    }

    // Restrict gathering and scattering to the elements touched by a select.
    // Keep the plane distance of the original RAM, even for a one-word view.
    fn subword(&self, i: usize, bit: usize, width: usize) -> Option<(SignalSlot, usize)> {
        let signal = self.signals[i];
        let mut layout = signal.array_layout?;
        let end = bit.checked_add(width)?;
        if !self.references.is_empty() || self.working.is_some() || width == 0 || end > signal.width
        {
            return None;
        }
        let first = bit / layout.element_width;
        let last = end.div_ceil(layout.element_width);
        if last > layout.element_count {
            return None;
        }
        let within = bit % layout.element_width;
        let offset = signal.offset + first * layout.element_stride;
        if !(self.backend.four_state && signal.is_4state)
            && within.is_multiple_of(8)
            && get_byte_size(width) * 8 == width
            && last == first + 1
        {
            return Some((
                SignalSlot {
                    offset: offset + within / 8,
                    width,
                    is_4state: false,
                    array_layout: None,
                },
                0,
            ));
        }
        layout.element_count = last - first;
        Some((
            SignalSlot {
                offset,
                width: layout.element_count * layout.element_width,
                array_layout: Some(layout),
                ..signal
            },
            within,
        ))
    }

    fn field(&self, i: usize, bit: usize, width: usize) -> Option<(SignalSlot, usize, usize)> {
        if !self.references.is_empty() || self.working.is_some() {
            return None;
        }
        locate_field(self.signals[i], bit, width)
    }

    #[inline(always)]
    fn lane_bits(&self, i: usize, bit: usize, width: usize) -> Option<(u64, u64)> {
        if !self.references.is_empty() || self.working.is_some() {
            return None;
        }
        read_lane(self.backend, self.signals[i], bit, width)
    }

    fn read_part(&self, i: usize, bit: usize, width: usize) -> Option<SIRValue> {
        if let Some((data, mask)) = self.lane_bits(i, bit, width) {
            return Some(SIRValue::new_four_state(data, mask));
        }
        let (signal, start) = self.subword(i, bit, width)?;
        let (payload, mask) = self.backend.get_four_state(signal);
        if signal.width == width {
            return Some(SIRValue::new_four_state(payload, mask));
        }
        let keep = low_mask(width);
        Some(SIRValue::new_four_state(
            (payload >> start) & &keep,
            (mask >> start) & keep,
        ))
    }

    // Sample the previous planes at publication. An earlier write in
    // the same slot can have modified a neighboring part of this word.
    #[cfg(target_endian = "little")]
    fn observed_word(&mut self, write: &Write, data: u64, unknown: u64) -> Option<()> {
        let signal = self.signals[write.dest];
        if signal.array_layout.is_some()
            || write.width == 0
            || write.offset.checked_add(write.width)? > signal.width
        {
            return None;
        }
        let old = self.lane_bits(write.dest, 0, signal.width)?;
        let field = narrow_mask(write.width) << write.offset;
        let merge = |prev: u64, v: u64| (prev & !field) | ((v << write.offset) & field);
        let bits = merge(old.0, data);
        let mask = merge(old.1, unknown);
        let new = if self.backend.four_state && signal.is_4state {
            (bits, mask)
        } else {
            (bits & !mask, 0)
        };
        self.put_lane(signal, new.0, new.1);
        self.observer.after_word(self.backend, write.dest, old, new);
        Some(())
    }

    fn apply(&mut self, write: Write) {
        let observed = self.observer.observed(write.dest);
        #[cfg(target_endian = "little")]
        if let SampledValue::Word(bits, mask) = &write.value
            && observed
            && self.observed_word(&write, *bits, *mask).is_some()
        {
            return;
        }
        #[cfg(target_endian = "little")]
        if let SampledValue::Word(bits, mask) = &write.value
            && self.signals[write.dest].width == write.width
            && (1..=64).contains(&write.width)
            && self.references.is_empty()
            && !observed
        {
            let signal = self.signals[write.dest];
            if *mask == 0 {
                self.backend.set(signal, *bits);
                return;
            }
            if signal.array_layout.is_none() {
                let keep = narrow_mask(write.width);
                self.put_lane(signal, *bits & keep, *mask & keep);
                return;
            }
        }
        if write.width != self.signals[write.dest].width
            && let Some((signal, bit, plane)) = self.field(write.dest, write.offset, write.width)
            && !observed
        {
            celox_runtime::backend::SimBackend::mark_vcd_signal(
                self.backend,
                self.signals[write.dest],
            );
            let masked = self.backend.four_state && signal.is_4state;
            let mem = memory_bytes(self.backend.memory.as_mut_slice());
            write.value.write_field(
                &mut mem[signal.offset..],
                bit,
                write.width,
                masked.then_some(plane),
            );
            return;
        }
        if let Some((part, start)) = self.subword(write.dest, write.offset, write.width)
            && !observed
        {
            let value = if part.width == write.width {
                write.value.into_value()
            } else {
                let (data, mask) = self.backend.get_four_state(part);
                Self::merge_bits(
                    SIRValue::new_four_state(data, mask),
                    part.width,
                    start,
                    write.width,
                    write.value.into_value(),
                )
            };
            celox_runtime::backend::SimBackend::mark_vcd_signal(
                self.backend,
                self.signals[write.dest],
            );
            self.store_signal(part, value);
            return;
        }
        let dest = write.dest;
        let value = self.merged(write);
        self.store(dest, value);
    }

    // False means the write was staged inline or missed its destination.
    // A true result suspends the process to let the scheduler queue it.
    fn stage_nba(&mut self, action: &Action, nba: &Nba) -> Exec<bool> {
        let Action::Nonblocking(dest, pos, width, rhs, time, character, _) = action else {
            unreachable!()
        };
        if !nba
            .pending
            .is_some_and(|flag| self.backend.get_as::<u8>(flag) != 0)
        {
            if let Sample::Dynamic(delay) = time {
                let ticks = self.delay_ticks(delay)?;
                self.backend
                    .set(nba.delay.expect("variable delay slot"), ticks);
            }
            if let Some(index) = character {
                let value = self.expr(index)?;
                self.store_signal(nba.string_index.expect("character index slot"), value);
            }
            let value = if let Sample::Dynamic(offset) = pos {
                // Capture the intersection now, before later statements
                // change the index. A zero-width update has no effect.
                let slots = nba.position.expect("variable position slots");
                let Some(write) = self.slice_write(*dest, offset, *width, rhs)? else {
                    return Ok(false);
                };
                self.backend.set(slots.offset, write.offset as u64);
                self.backend.set(slots.width, write.width as u64);
                write.value.into_value()
            } else {
                self.expr(rhs)?
            };
            self.store_signal(nba.value, value);
            if let Some(flag) = nba.pending {
                self.backend.set(flag, 1u8);
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn delay_ticks(&mut self, duration: &Expr) -> Exec<u64> {
        let value = self.expr(duration)?;
        let amount = if value.mask.is_zero() {
            value
                .payload
                .to_u64()
                .ok_or_else(|| SimulatorErrorCode::Runtime {
                    message: "simulation delay overflows the simulation time range".into(),
                    signals: Vec::new(),
                })?
        } else {
            0
        };
        Ok(amount)
    }

    // Evaluate pure scalar trees without constructing a BigUint for every
    // node. This never executes a call, changes state or consumes an index.
    #[cfg(target_endian = "little")]
    fn word(&self, e: &Expr) -> Option<u64> {
        if !(1..=64).contains(&e.width) {
            return None;
        }
        let bits = match &e.op {
            Op::Read(i) if self.signals[*i].width == e.width => {
                let (data, mask) = self.lane_bits(*i, 0, e.width)?;
                if mask != 0 {
                    return None;
                }
                data
            }
            Op::Const(value, mask) if mask.is_zero() => value.to_u64()?,
            Op::Binary(op @ (BinaryOp::EqCase | BinaryOp::NeCase), a, b)
                if let Some(unknown) = self.parity_unknown(a, b) =>
            {
                u64::from(unknown == (*op == BinaryOp::EqCase))
            }
            // Match the general evaluator's short-circuit rules. The
            // skipped operand need not be a word or even a pure expression.
            Op::Binary(BinaryOp::LogicAnd, a, b) => {
                u64::from(self.word(a)? != 0 && self.word(b)? != 0)
            }
            Op::Binary(BinaryOp::LogicOr, a, b) => {
                u64::from(self.word(a)? != 0 || self.word(b)? != 0)
            }
            Op::Binary(op, a, b) => {
                let lhs = self.word(a)?;
                let rhs = self.word(b)?;
                // word() already masked each operand. No promotion or
                // result truncation is needed for equal-width bitwise ops.
                match op {
                    BinaryOp::Eq => return Some(u64::from(lhs == rhs)),
                    BinaryOp::Ne => return Some(u64::from(lhs != rhs)),
                    BinaryOp::And if a.width == b.width && e.width == a.width => {
                        return Some(lhs & rhs);
                    }
                    BinaryOp::Or if a.width == b.width && e.width == a.width => {
                        return Some(lhs | rhs);
                    }
                    BinaryOp::Xor if a.width == b.width && e.width == a.width => {
                        return Some(lhs ^ rhs);
                    }
                    _ => {}
                }
                if self.backend.four_state
                    && rhs == 0
                    && matches!(
                        op,
                        BinaryOp::DivS | BinaryOp::DivU | BinaryOp::RemU | BinaryOp::RemS
                    )
                {
                    return None;
                }
                crate::interpreter::alu_binary_u64(
                    op, lhs, rhs, a.width, b.width, e.width, a.signed,
                )
            }
            Op::Unary(UnaryOp::Ident, a) => {
                let v = self.word(a)?;
                if e.signed && e.width > a.width && v >> (a.width - 1) != 0 {
                    v | !narrow_mask(a.width)
                } else {
                    v
                }
            }
            Op::Unary(UnaryOp::ToTwoState, a) => self.word(a)?,
            Op::Unary(UnaryOp::BitNot, a) if e.width == a.width => !self.word(a)?,
            Op::Unary(UnaryOp::LogicNot, a) => u64::from(self.word(a)? == 0),
            Op::ElementOffset(a, ..) | Op::Window(a, ..) if e.width == a.width => self.word(a)?,
            Op::Select(a, start) => self.selected_word(a, *start, e.width)?,
            Op::Slice(a, index) => {
                let n = self.position_word(index)?;
                if index.signed && n >> (index.width - 1) != 0 {
                    return None;
                }
                self.selected_word(a, usize::try_from(n).ok()?, e.width)?
            }
            Op::Mux(test, a, b) => self.word(if self.word(test)? != 0 { a } else { b })?,
            Op::Concat(parts) => {
                let mut bits = 0u64;
                for part in parts {
                    bits = bits.checked_shl(part.width.try_into().ok()?).unwrap_or(0)
                        | self.word(part)?;
                }
                bits
            }
            _ => return None,
        };
        Some(bits & (u64::MAX >> (64 - e.width)))
    }

    #[cfg(target_endian = "little")]
    #[inline(always)]
    fn selected_word(&self, a: &Expr, bit: usize, width: usize) -> Option<u64> {
        if bit.checked_add(width)? > a.width {
            return None;
        }
        if let Op::Read(i) = a.op
            && self.signals[i].width == a.width
        {
            let (data, mask) = self.lane_bits(i, bit, width)?;
            return (mask == 0).then_some(data);
        }
        Some(self.word(a)? >> bit)
    }

    fn expr(&mut self, e: &Expr) -> Exec<SIRValue> {
        self.operand(e, self.backend.four_state)
    }

    fn operand(&mut self, e: &Expr, keep_unknown: bool) -> Exec<SIRValue> {
        #[cfg(target_endian = "little")]
        if matches!(
            e.op,
            Op::Binary(..) | Op::Unary(..) | Op::Mux(..) | Op::Read(_)
        ) && let Some(value) = self.word(e)
        {
            return Ok(SIRValue::new(value));
        }
        self.expr_general(e, keep_unknown)
    }

    // Callers that already tried word() can enter here without walking
    // the same expression twice when an operand contains X or Z.
    fn expr_general(&mut self, e: &Expr, keep_unknown: bool) -> Exec<SIRValue> {
        use crate::interpreter::{alu_binary, alu_unary, eval_mux};
        let w = e.width;
        Ok(match &e.op {
            Op::Read(i) => self.read(*i),
            Op::Checked(site, condition, value) => {
                if !self.test(condition)? {
                    self.emit(*site, &[])?;
                }
                self.operand(value, keep_unknown)?
            }
            Op::Time(unit) => {
                let ticks = self
                    .backend
                    .get(self.time.ok_or(SimulatorErrorCode::InternalError)?)
                    .to_u64()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                // Split quotient and remainder to avoid overflowing at u64::MAX.
                let rounded = ticks / unit + u64::from(ticks % unit >= unit.div_ceil(2));
                SIRValue::new(if w == 32 {
                    rounded & u64::from(u32::MAX)
                } else {
                    rounded
                })
            }
            Op::Error(message) => {
                return Err(SimulatorErrorCode::Runtime {
                    message: (*message).into(),
                    signals: Vec::new(),
                });
            }
            Op::Array(call) => self.array(call, w)?,
            Op::Invoke(call) => self.invoke(call)?.into_value(),
            Op::Object(method, args) => self.object(method, args)?,
            Op::Container(method, layout, args) => self.container(*method, *layout, args, w)?,
            Op::Resolve(drives, args) => {
                let mut levels = vec![(7, 8); w];
                for (&(offset, zero, one), arg) in drives.iter().zip(args) {
                    let value = self.expr(arg)?;
                    for (bit, level) in levels[offset..offset + arg.width].iter_mut().enumerate() {
                        let bit = bit as u64;
                        let drive = match (value.mask.bit(bit), value.payload.bit(bit)) {
                            (true, false) => continue,
                            (true, true) => (7 - zero, 8 + one),
                            (false, true) => (8 + one, 8 + one),
                            (false, false) => (7 - zero, 7 - zero),
                        };
                        *level = resolve_channel(*level, drive);
                    }
                }
                let mut value = BigUint::zero();
                let mut mask = BigUint::zero();
                for (bit, (lo, hi)) in levels.into_iter().enumerate() {
                    if lo >= 9 {
                        value.set_bit(bit as u64, true);
                    } else if hi > 6 && self.backend.four_state {
                        mask.set_bit(bit as u64, true);
                        value.set_bit(bit as u64, lo < 7 || hi > 8);
                    }
                }
                SIRValue::new_four_state(value, mask)
            }
            Op::ReadSequence(load, args) => self.read_sequence(load, args)?,
            Op::ReadMemory(load, args) => self.read_memory(load, args)?,
            Op::TimeFormat(string, args) => self.time_format(*string, args)?,
            Op::String(bytes) => SIRValue::new(self.backend.heap.intern(bytes)),
            Op::StringMethod(method, args) => self.string_method(method, args, w)?,
            Op::StringCompare(op, a, b) => {
                let a = self
                    .expr(a)?
                    .payload
                    .to_u32()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let b = self
                    .expr(b)?
                    .payload
                    .to_u32()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let a = self.backend.heap.string(a);
                let b = self.backend.heap.string(b);
                let result = match op {
                    BinaryOp::Eq => a == b,
                    BinaryOp::Ne => a != b,
                    BinaryOp::LtU => a < b,
                    BinaryOp::LeU => a <= b,
                    BinaryOp::GtU => a > b,
                    BinaryOp::GeU => a >= b,
                    _ => return Err(SimulatorErrorCode::InternalError),
                };
                SIRValue::new(u8::from(result))
            }
            Op::Const(v, m) => SIRValue::new_four_state(v.clone(), m.clone()),
            Op::Channel {
                endpoints,
                resistive,
            } => {
                let mut read = |e: &Expr| {
                    let bits = self
                        .expr(e)?
                        .payload
                        .to_u8()
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    Ok((bits & 15, bits >> 4))
                };
                let left = read(&endpoints[0])?;
                let (low, high) = match endpoints.get(1) {
                    Some(right) => resolve_channel(left, read(right)?),
                    None => {
                        // Table 28-8 is symmetric around the two high-Z levels.
                        let map = if *resistive {
                            [2, 2, 4, 5, 5, 6, 6, 7]
                        } else {
                            [1, 1, 2, 3, 4, 5, 6, 7]
                        };
                        let pass = |i: u8| {
                            if i < 8 {
                                map[i as usize]
                            } else {
                                15 - map[(15 - i) as usize]
                            }
                        };
                        (pass(left.0), pass(left.1))
                    }
                };
                SIRValue::new(low | (high << 4))
            }
            Op::RealCount(input) => {
                use num_traits::FromPrimitive;
                let value = self.expr(input)?;
                let bits = value
                    .payload
                    .to_u64()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let count = if input.width == 32 {
                    f64::from(f32::from_bits(bits as u32))
                } else {
                    f64::from_bits(bits)
                };
                // Nonfinite or negative counts do not start a repetition.
                SIRValue::new(BigUint::from_f64(count.round()).unwrap_or_default())
            }
            Op::ElementOffset(index, ..) | Op::Window(index, ..) => {
                self.operand(index, keep_unknown)?
            }
            Op::Index(None, index) => {
                let outer = std::mem::take(&mut self.index_values);
                let result = self.operand(index, keep_unknown);
                self.index_values = outer;
                result?
            }
            Op::Index(Some(i), call) => {
                if let Some(Some(saved)) = self.index_values.get(*i) {
                    saved.clone()
                } else {
                    let value = self.operand(call, keep_unknown)?;
                    if self.index_values.len() <= *i {
                        self.index_values.resize(i + 1, None);
                    }
                    self.index_values[*i] = Some(value.clone());
                    value
                }
            }
            Op::Unary(UnaryOp::Ident, a) => {
                resize_direct(self.operand(a, keep_unknown)?, a.width, e)
            }
            Op::Unary(UnaryOp::Float { op, precision }, a) if a.width > 64 || w > 64 => {
                wide_real(self.operand(a, keep_unknown)?, *op, *precision)
            }
            Op::Unary(op, a) => {
                alu_unary(op, &self.operand(a, keep_unknown)?, a.width, a.signed, w)
                    .map_err(error_code)?
            }
            Op::Power(base, exp) => {
                let signed_base = base.signed;
                let base = self.operand(base, keep_unknown)?;
                let exponent = self.operand(exp, keep_unknown)?;
                // A single X or Z bit makes the entire power unknown.
                if !base.mask.is_zero() || !exponent.mask.is_zero() {
                    let mask = low_mask(w);
                    SIRValue::new_four_state(mask.clone(), mask)
                } else if exp.signed && exponent.payload.bit(exp.width as u64 - 1) {
                    if base.payload.is_zero() && self.backend.four_state {
                        let mask = low_mask(w);
                        SIRValue::new_four_state(mask.clone(), mask)
                    } else if base.payload == BigUint::from(1u8) {
                        SIRValue::new(1u8)
                    } else if signed_base && base.payload == low_mask(w) {
                        if exponent.payload.bit(0) {
                            base
                        } else {
                            SIRValue::new(1u8)
                        }
                    } else {
                        SIRValue::new(0u8)
                    }
                } else {
                    // Reducing at each multiplication bounds intermediate
                    // values even for a very wide run-time exponent.
                    SIRValue::new(
                        base.payload
                            .modpow(&exponent.payload, &(BigUint::from(1u8) << w)),
                    )
                }
            }
            Op::Binary(op, a, b) => {
                // Case equality observes the mask of the complete operand
                // (including nested selects) before any storage conversion.
                let keep_unknown =
                    keep_unknown || matches!(op, BinaryOp::EqCase | BinaryOp::NeCase);
                let left = self.operand(a, keep_unknown)?;
                // Only evaluate a side-effecting operand if it can affect
                // the result. An unknown left side still needs the right.
                if (*op == BinaryOp::LogicAnd && left.payload.is_zero() && left.mask.is_zero())
                    || (*op == BinaryOp::LogicOr && crate::interpreter::logic_truth(&left, a.width))
                {
                    return Ok(SIRValue::new(u8::from(*op == BinaryOp::LogicOr)));
                }
                alu_binary(
                    op,
                    &left,
                    &self.operand(b, keep_unknown)?,
                    a.width,
                    b.width,
                    w,
                    a.signed,
                    self.backend.four_state,
                )
                .map_err(error_code)?
            }
            Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
                let condition = self.operand(c, keep_unknown)?;
                // A known choice evaluates one arm. Its owned planes only
                // need truncation, including when they contain Z bits.
                if condition.mask.is_zero() {
                    let set = condition
                        .payload
                        .trailing_zeros()
                        .is_some_and(|bit| bit < c.width as u64);
                    truncate_direct(self.operand(if set { a } else { b }, keep_unknown)?, w)
                } else if crate::interpreter::logic_truth(&condition, c.width) {
                    truncate_direct(self.operand(a, keep_unknown)?, w)
                } else if let Op::ElementMux(layout, ..) = &e.op {
                    if layout.width != w {
                        return Err(SimulatorErrorCode::InternalError);
                    }
                    let a = self.operand(a, keep_unknown)?;
                    let b = self.operand(b, keep_unknown)?;
                    let (payload, mask) = layout
                        .merge_elements((a.payload, a.mask), (b.payload, b.mask))
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    SIRValue { payload, mask }
                } else {
                    // An ambiguous integral conditional maps even shared Z
                    // bits to X (IEEE 1800-2023, Table 11-20).
                    let mut merged = eval_mux(
                        &condition,
                        &self.operand(a, keep_unknown)?,
                        &self.operand(b, keep_unknown)?,
                        c.width,
                        w,
                    );
                    merged.payload |= &merged.mask;
                    merged
                }
            }
            Op::Select(a, lsb) => {
                if let Op::Read(i) = a.op
                    && let Some(part) = self.read_part(i, *lsb, w)
                {
                    return Ok(part);
                }
                let mut value = self.operand(a, keep_unknown)?;
                value.payload >>= *lsb;
                value.mask >>= *lsb;
                truncate_direct(value, w)
            }
            Op::Slice(a, lsb) => {
                let window = self.operand_window(lsb, a.width, w, keep_unknown)?;
                if let Op::Read(i) = a.op
                    && let Some(slice) = &window
                    && slice.width == w
                    && let Some(part) = self.read_part(i, slice.object, w)
                {
                    return Ok(part);
                }
                let value = window.map(|_| self.operand(a, keep_unknown)).transpose()?;
                Self::selected(value, window, w, keep_unknown)
            }
            Op::Lookup(args) => {
                let (selector, rest) = args
                    .split_first()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let (default, pairs) =
                    rest.split_last().ok_or(SimulatorErrorCode::InternalError)?;
                let selector = self.operand(selector, keep_unknown)?;
                let mut selected = default;
                for [key, value] in pairs.as_chunks::<2>().0 {
                    let key = self.operand(key, keep_unknown)?;
                    if selector.payload == key.payload && selector.mask == key.mask {
                        selected = value;
                        break;
                    }
                }
                self.operand(selected, keep_unknown)?
            }
            Op::Gather(parts, args) => {
                let inputs = args
                    .iter()
                    .map(|arg| self.operand(arg, keep_unknown))
                    .collect::<Exec<Vec<_>>>()?;
                let mut value = SIRValue::new(0u8);
                for part in parts {
                    let mask = low_mask(part.width);
                    value.payload <<= part.width;
                    value.mask <<= part.width;
                    if let Some((index, shift)) = part.source {
                        let input = &inputs[index];
                        let bits = (&input.payload >> shift) & &mask;
                        let unknown = (&input.mask >> shift) & &mask;
                        if part.two_state {
                            value.payload |= bits & (mask ^ unknown);
                        } else {
                            value.payload |= bits;
                            value.mask |= unknown;
                        }
                    } else if !part.two_state {
                        value.payload |= &mask;
                        value.mask |= mask;
                    }
                }
                value
            }
            Op::CountBits(args) => {
                let data = self.operand(&args[0], keep_unknown)?;
                // Use the two planes of each control's low bit as an index.
                // Counting their intersections takes one pass per plane,
                // independent of the number of controls.
                let mut selected = [false; 4];
                for arg in &args[1..] {
                    let control = self.operand(arg, keep_unknown)?;
                    let index =
                        (control.mask.bit(0) as usize) * 2 + control.payload.bit(0) as usize;
                    selected[index] = true;
                }
                let x = (&data.payload & &data.mask).count_ones();
                let z = data.mask.count_ones() - x;
                let ones = data.payload.count_ones() - x;
                let zeros = args[0].width as u64 - ones - x - z;
                let count = [zeros, ones, z, x]
                    .into_iter()
                    .zip(selected)
                    .filter_map(|(count, include)| include.then_some(count))
                    .sum::<u64>();
                SIRValue::new(count)
            }
            Op::Concat(parts) => {
                let mut value = SIRValue::new(0u8);
                for p in parts {
                    let next = self.operand(p, keep_unknown)?;
                    value.payload = (value.payload << p.width) | next.payload;
                    value.mask = (value.mask << p.width) | next.mask;
                }
                value
            }
        })
    }

    fn time_format(&mut self, string: bool, args: &[Expr]) -> Exec<SIRValue> {
        use celox_design::time_format::*;
        let [units, precision, suffix, width, tick] = args else {
            return Err(SimulatorErrorCode::InternalError);
        };
        let error = |message: String| SimulatorErrorCode::Runtime {
            message,
            signals: Vec::new(),
        };
        let number = |eval: &mut Self, e: &Expr| -> Exec<i32> {
            let v = eval.expr(e)?;
            Ok(v.payload
                .to_u32()
                .ok_or(SimulatorErrorCode::InternalError)? as i32)
        };
        let units = number(self, units)?;
        let precision = number(self, precision)?;
        let value = self.expr(suffix)?;
        let known = &value.payload ^ (&value.payload & value.mask);
        let bytes = if string {
            self.backend
                .heap
                .string(known.to_u32().ok_or(SimulatorErrorCode::InternalError)?)
                .to_vec()
        } else if known.is_zero() {
            Vec::new()
        } else {
            known.to_bytes_be()
        };
        let width = number(self, width)?;
        let tick = number(self, tick)?;
        if bytes.len() > SUFFIX_BYTES {
            return Err(error(format!(
                "`$timeformat` suffix longer than {SUFFIX_BYTES} characters"
            )));
        }
        if !(-15..=2).contains(&units) {
            return Err(error(
                "`$timeformat` units number is outside -15..2 (IEEE 1800-2023 20.4.3)".into(),
            ));
        }
        for (value, name, max) in [
            (precision, "precision number", MAX_PRECISION),
            (width, "minimum field width", MAX_FIELD_WIDTH),
        ] {
            if value < 0 {
                return Err(error(format!(
                    "`$timeformat` {name} is outside 0.. (IEEE 1800-2023 20.4.3)"
                )));
            }
            if value > max {
                return Err(error(format!(
                    "`$timeformat` {name} above {max} is not supported"
                )));
            }
        }
        Ok(SIRValue::new(
            (BigUint::from(1u8) << SET)
                | (BigUint::from(units.wrapping_sub(tick) as u32) << UNITS)
                | (BigUint::from(precision as u32) << PRECISION)
                | (BigUint::from(width as u32) << FIELD_WIDTH)
                | (BigUint::from_bytes_be(&bytes) << SUFFIX)
                | (BigUint::from(bytes.len()) << SUFFIX_LENGTH),
        ))
    }

    fn string_method(
        &mut self,
        method: &celox_frontend_core::direct::StringMethod,
        args: &[Expr],
        width: usize,
    ) -> Exec<SIRValue> {
        use celox_frontend_core::direct::StringMethod;
        use celox_heap::ops;

        let result = match method {
            StringMethod::Inside(patterns) => {
                use celox_frontend_core::direct::StringPattern;
                let mut args = args.iter();
                let mut next = |eval: &mut Self| -> Exec<u32> {
                    let expr = args.next().ok_or(SimulatorErrorCode::InternalError)?;
                    eval.expr(expr)?
                        .payload
                        .to_u32()
                        .ok_or(SimulatorErrorCode::InternalError)
                };
                let input = next(self)?;
                for pattern in patterns {
                    let matched = match pattern {
                        StringPattern::Value => {
                            let value = next(self)?;
                            self.backend.heap.string(input) == self.backend.heap.string(value)
                        }
                        StringPattern::Range { low, high } => {
                            let lower = if *low { Some(next(self)?) } else { None };
                            let upper = if *high { Some(next(self)?) } else { None };
                            let heap = &self.backend.heap;
                            lower.is_none_or(|l| heap.string(l) <= heap.string(input))
                                && upper.is_none_or(|h| heap.string(input) <= heap.string(h))
                        }
                    };
                    if matched {
                        return Ok(SIRValue::new(1u8));
                    }
                }
                return Ok(SIRValue::new(0u8));
            }
            StringMethod::FromHandle => {
                let value = self.expr(&args[0])?;
                // An ambiguous string selection yields the empty string.
                return Ok(if value.mask.is_zero() {
                    value
                } else {
                    SIRValue::new(0u8)
                });
            }
            StringMethod::ArrayBits(count) => {
                let array = self.expr(&args[0])?;
                let mut bits = 0u32;
                for i in 0..*count {
                    let offset = i * celox_design::HANDLE_WIDTH;
                    let mask = low_mask(celox_design::HANDLE_WIDTH);
                    if ((&array.mask >> offset) & &mask).is_zero() {
                        let handle = ((&array.payload >> offset) & mask)
                            .to_u32()
                            .ok_or(SimulatorErrorCode::InternalError)?;
                        let len = self.backend.heap.string(handle).len() as u32;
                        bits = bits.wrapping_add(len.wrapping_mul(8));
                    }
                }
                return Ok(SIRValue::new(bits));
            }
            StringMethod::FromBits => {
                let value = self.expr(&args[0])?;
                let known = &value.payload ^ (&value.payload & value.mask);
                u64::from(self.backend.heap.intern(&known.to_bytes_be()))
            }
            StringMethod::Concat => {
                let mut bytes = Vec::new();
                for arg in args {
                    let value = self.expr(arg)?;
                    if value.mask.is_zero() {
                        let handle = value
                            .payload
                            .to_u32()
                            .ok_or(SimulatorErrorCode::InternalError)?;
                        bytes.extend_from_slice(self.backend.heap.string(handle));
                    }
                }
                u64::from(self.backend.heap.intern(&bytes))
            }
            StringMethod::Call { code, freeze } => {
                let mut operands = [0; 3];
                for (arg, operand) in args.iter().zip(&mut operands) {
                    let value = self.expr(arg)?;
                    *operand = value
                        .payload
                        .to_u64()
                        .ok_or(SimulatorErrorCode::InternalError)?
                        & !value
                            .mask
                            .to_u64()
                            .ok_or(SimulatorErrorCode::InternalError)?;
                }
                let [a, b, c] = operands;
                let a = if *code == ops::PUTC {
                    self.backend.heap.call(ops::COPY, a, 0, 0)
                } else {
                    a
                };
                let value = self.backend.heap.call(*code, a, b, c);
                if *freeze {
                    self.backend.heap.call(ops::FREEZE, value, 0, 0)
                } else {
                    value
                }
            }
        };
        Ok(SIRValue::new(result & (u64::MAX >> (64 - width))))
    }

    fn test(&mut self, e: &Expr) -> Exec<bool> {
        #[cfg(target_endian = "little")]
        if self.backend.four_state
            && let Some(value) = self.scalar_test(e)
        {
            return Ok(value);
        }
        #[cfg(target_endian = "little")]
        if let Some(v) = self.word(e) {
            return Ok(v != 0);
        }
        Ok(crate::interpreter::logic_truth(
            &self.expr_general(e, self.backend.four_state)?,
            e.width,
        ))
    }

    fn emit(&mut self, site: usize, exprs: &[Expr]) -> Exec {
        let (kind, timestamp, deferred) = self.sites[site];
        let mut args = exprs
            .iter()
            .map(|e| self.expr(e))
            .collect::<Exec<Vec<_>>>()?;
        if timestamp {
            args.push(SIRValue::new(
                self.backend
                    .get(self.time.ok_or(SimulatorErrorCode::InternalError)?),
            ));
        }
        // The buffer and its layout are allocated together in allocate().
        unsafe {
            Machine::write_event_record(
                &self.backend.layout,
                self.backend.runtime_event_buffer.as_mut_ptr().cast(),
                site as u32,
                &args,
            );
        }
        // A fatal in a function must also unwind its callers. The host
        // renders the captured operands after the activation has stopped.
        if kind.is_fatal() && !deferred {
            return Err(SimulatorErrorCode::DetectedTrueLoopCode(
                celox_runtime::comb_fatal_code(site as u32),
            ));
        }
        Ok(())
    }

    fn invoke(&mut self, call: &celox_frontend_core::direct::Invocation) -> Exec<SampledValue> {
        if self.depth >= celox_sir::MAX_CALL_DEPTH {
            return Err(SimulatorErrorCode::Runtime {
                message: format!("call depth exceeds {}", celox_sir::MAX_CALL_DEPTH),
                signals: Vec::new(),
            });
        }
        let base = self.backend.direct_values.len();
        self.depth += 1;
        // Expression and statement trees remain recursive even though the
        // HDL activation record lives in the state image.
        #[cfg(not(target_family = "wasm"))]
        let result = stacker::maybe_grow(128 * 1024, 1024 * 1024, || self.invoke_frame(call));
        #[cfg(target_family = "wasm")]
        let result = self.invoke_frame(call);
        self.depth -= 1;
        self.backend.direct_values.truncate(base);
        result
    }

    fn publish_call_values(&mut self, range: std::ops::Range<usize>) {
        for at in range {
            let CallValue { slot, value } = self.backend.direct_values[at].take().unwrap();
            self.store_call_value(slot, value);
        }
    }

    fn store_call_value(&mut self, slot: usize, value: SampledValue) {
        #[cfg(target_endian = "little")]
        if let SampledValue::Word(bits, mask) = &value
            && self.references.is_empty()
            && self.working.is_none()
            && !self.observer.observed(slot)
            && let signal = self.signals[slot]
            && signal.array_layout.is_none()
            && (1..=64).contains(&signal.width)
        {
            let keep = narrow_mask(signal.width);
            self.put_lane(signal, *bits & keep, *mask & keep);
            return;
        }
        self.store(slot, value.into_value());
    }

    fn capture_slot(&mut self, i: usize) -> SampledValue {
        #[cfg(target_endian = "little")]
        if self.signals[i].array_layout.is_none()
            && let Some((bits, mask)) = self.lane_bits(i, 0, self.signals[i].width)
        {
            return SampledValue::Word(bits, mask);
        }
        SampledValue::Wide(self.read(i))
    }

    fn invoke_frame(
        &mut self,
        call: &celox_frontend_core::direct::Invocation,
    ) -> Exec<SampledValue> {
        let id = call.function;
        let args = &call.arguments;
        let function = self
            .functions
            .get(&id)
            .ok_or(SimulatorErrorCode::InternalError)?;
        // Evaluate all actuals in the caller, including nested invocations
        // of this same function, before installing the automatic frame.
        let references = call
            .references
            .iter()
            .map(|(formal, place)| {
                self.capture_reference(place)
                    .map(|target| (*formal, target))
            })
            .collect::<Exec<Vec<_>>>()?;
        let actuals = self.backend.direct_values.len();
        self.backend
            .direct_values
            .reserve(args.len() + function.locals.len() + call.outputs.len());
        for (position, e) in args.iter().enumerate() {
            let value = self.sample_value(e, 0)?;
            if let Some(&slot) = call.parameters.get(position) {
                self.backend
                    .direct_values
                    .push(Some(CallValue { slot, value }));
            }
        }
        let saved = self.backend.direct_values.len();
        // Ref formals have no local value. Restoring a caller's alias here
        // would undo the callee's writes through a forwarded reference.
        for &slot in &function.locals {
            if !references.iter().any(|&(formal, _)| formal == slot) {
                let value = self.capture_slot(slot);
                self.backend
                    .direct_values
                    .push(Some(CallValue { slot, value }));
            }
        }
        let outputs = self.backend.direct_values.len();
        self.publish_call_values(actuals..saved);
        let previous = self.references.len();
        self.references.extend(references);
        let result: Exec<SampledValue> = (|| {
            self.function_steps(&function.body)?;
            for (dest, value) in &call.outputs {
                let value = self.sample_value(value, 0)?;
                self.backend
                    .direct_values
                    .push(Some(CallValue { slot: *dest, value }));
            }
            // Capture the result before restoring automatic storage or
            // copying out any output argument that can alias the caller.
            Ok(function.result.map_or_else(
                || SampledValue::Wide(SIRValue::new(0u8)),
                |i| self.capture_slot(i),
            ))
        })();
        self.references.truncate(previous);
        self.publish_call_values(saved..outputs);
        let result = result?;
        self.publish_call_values(outputs..self.backend.direct_values.len());
        Ok(result)
    }

    fn sample(&mut self, stmt: &Stmt) -> Exec<Option<Write>> {
        match stmt {
            Stmt::Assign(dest, e) => Ok(Some(Write {
                dest: *dest,
                offset: 0,
                width: self.signals[*dest].width,
                value: self.sample_value(e, 0)?,
            })),
            Stmt::Store(dest, lsb, width, e) => self.slice_write(*dest, lsb, *width, e),
            _ => Err(SimulatorErrorCode::InternalError),
        }
    }

    /// A part-select in a concatenation can itself expand into guarded
    /// writes, one per bit that lies within the selected array element.
    fn sample_parts(&mut self, parts: &[Stmt], writes: &mut Vec<Write>) -> Exec {
        for part in parts {
            match part {
                Stmt::If(cond, yes, no) => {
                    let branch = if self.test(cond)? { yes } else { no };
                    self.sample_parts(branch, writes)?;
                }
                Stmt::Parallel(body) | Stmt::Block(body) => self.sample_parts(body, writes)?,
                _ => {
                    if let Some(write) = self.sample(part)? {
                        writes.push(write);
                    }
                }
            }
        }
        Ok(())
    }

    // Return None if the assignment needs ordinary expression evaluation.
    // A wire or constant part-select can copy X/Z bits without building
    // big integer planes. Read both planes before writing either of them.
    #[cfg(target_endian = "little")]
    fn copy_lane(&mut self, target: SignalSlot, e: &Expr) -> Option<()> {
        if e.width != target.width || target.array_layout.is_some() {
            return None;
        }
        let (src, bit) = match &e.op {
            Op::Select(src, bit) => (src.as_ref(), *bit),
            Op::Read(_) => (e, 0),
            _ => return None,
        };
        let Op::Read(i) = src.op else { return None };
        if self.signals[i].width != src.width {
            return None;
        }
        let (value, mask) = self.lane_bits(i, bit, e.width)?;
        self.put_lane(target, value, mask);
        Some(())
    }

    #[cfg(target_endian = "little")]
    fn put_lane(&mut self, target: SignalSlot, value: u64, mask: u64) {
        self.put_lane_bytes(
            target.offset,
            get_byte_size(target.width),
            target.is_4state && self.backend.four_state,
            value,
            mask,
        );
    }

    #[cfg(target_endian = "little")]
    #[inline]
    fn put_lane_bytes(
        &mut self,
        offset: usize,
        bytes: usize,
        four_state: bool,
        value: u64,
        mask: u64,
    ) {
        celox_runtime::backend::SimBackend::mark_vcd_range(self.backend, offset, bytes);
        let image = &mut self.backend.memory.as_mut_bytes()[offset..];
        if four_state && bytes == 1 {
            image[0] = value as u8;
            image[1] = mask as u8;
            return;
        }
        let data = if four_state {
            image[bytes..bytes * 2].copy_from_slice(&mask.to_le_bytes()[..bytes]);
            value
        } else {
            value & !mask
        };
        image[..bytes].copy_from_slice(&data.to_le_bytes()[..bytes]);
    }

    fn statement(&mut self, stmt: &Stmt, mut pending: Option<&mut Vec<Write>>) -> Exec<Flow> {
        match stmt {
            #[cfg(target_endian = "little")]
            Stmt::Assign(i, e)
                if pending.is_none()
                    && !self.observer.observed(*i)
                    && self.references.is_empty()
                    && self.signals[*i].width <= 64 =>
            {
                if let Op::Invoke(call) = &e.op {
                    let value = self.invoke(call)?;
                    self.store_call_value(*i, value);
                    return Ok(Flow::Next);
                }
                let target = self.signals[*i];
                if self.backend.four_state
                    && target.width == e.width
                    && target.array_layout.is_none()
                    && let Some((data, mask)) = self.scalar(e)
                {
                    self.put_lane(target, data, mask);
                    return Ok(Flow::Next);
                }
                if self.copy_lane(target, e).is_some() {
                    return Ok(Flow::Next);
                }
                if let Some(value) = self.word(e) {
                    self.backend.set(self.signals[*i], value);
                } else {
                    let value = self.expr_general(e, self.backend.four_state)?;
                    self.store(*i, value);
                }
            }
            Stmt::Assign(i, expr) if pending.is_none() && matches!(expr.op, Op::ReadMemory(..)) => {
                self.assign_memory(*i, expr)?
            }
            Stmt::Assign(..) | Stmt::Store(..) => {
                if let Some(write) = self.sample(stmt)? {
                    self.issue(write, pending);
                }
            }
            Stmt::For(spec) => {
                self.for_loop(spec, pending)?;
            }
            Stmt::Emit(site, exprs) => self.emit(*site, exprs)?,
            Stmt::Eval(e) => {
                self.expr(e)?;
            }
            Stmt::Break => return Ok(Flow::Break),
            Stmt::Continue => return Ok(Flow::Continue),
            Stmt::Disable(id) => return Ok(Flow::Disable(*id)),
            Stmt::Named(id, _, body) => {
                return match self.statements(body, pending)? {
                    Flow::Disable(target) if target == *id => Ok(Flow::Next),
                    flow => Ok(flow),
                };
            }
            Stmt::Loop {
                test,
                body,
                step,
                progress,
            } => {
                return self.run_loop(test, |eval, advancing| {
                    if !advancing {
                        return eval.statements(body, pending.as_deref_mut());
                    }
                    let before = progress.map(|(id, site)| (id, site, eval.read(id)));
                    let flow = eval.statements(step, pending.as_deref_mut())?;
                    if let Some((id, site, value)) = before
                        && eval.read(id) == value
                    {
                        eval.emit(site, &[])?;
                    }
                    Ok(flow)
                });
            }
            Stmt::RandomStream { state, seed, body } => {
                let saved = (self.random, self.signed_random);
                if let Some(seed) = seed {
                    self.random = Some((self.signals[*state], *seed));
                } else {
                    self.signed_random = Some(self.signals[*state]);
                }
                let result = self.statements(body, pending);
                (self.random, self.signed_random) = saved;
                return result;
            }
            Stmt::Call(body) => {
                let outermost = pending.is_some() && self.working.is_none();
                if outermost {
                    self.working = Some(HashMap::default());
                }
                for s in body {
                    self.statement(s, pending.as_deref_mut())?;
                }
                if outermost {
                    self.working = None;
                }
            }
            Stmt::CopyOut(store) => {
                if let Some(queue) = pending {
                    self.sample_parts(std::slice::from_ref(store.as_ref()), queue)?;
                } else {
                    return self.statement(store, None);
                }
            }
            Stmt::Blocking(s) | Stmt::Active(s) => return self.statement(s, None),
            Stmt::Parallel(body) => {
                // Resolve all RHSs and indices before any store can change
                // the call's view of the nonlocals.
                let mut writes = Vec::with_capacity(body.len());
                self.sample_parts(body, &mut writes)?;
                for write in writes {
                    self.issue(write, pending.as_deref_mut());
                }
            }
            Stmt::OnChange(..) | Stmt::Block(_) | Stmt::If(..) => {
                let body = match stmt {
                    Stmt::If(e, a, b) => {
                        if self.test(e)? {
                            a
                        } else {
                            b
                        }
                    }
                    Stmt::OnChange(_, body, _) | Stmt::Block(body) => body,
                    _ => unreachable!(),
                };
                return self.statements(body, pending);
            }
        }
        Ok(Flow::Next)
    }

    fn statements(&mut self, body: &[Stmt], mut pending: Option<&mut Vec<Write>>) -> Exec<Flow> {
        for s in body {
            let flow = self.statement(s, pending.as_deref_mut())?;
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    fn issue(&mut self, write: Write, pending: Option<&mut Vec<Write>>) {
        if let Some(queue) = pending {
            if self.working.is_some() {
                let mut next = self.merged(write.clone());
                if !self.signals[write.dest].is_4state || !self.backend.four_state {
                    next.payload &= low_mask(self.signals[write.dest].width) ^ &next.mask;
                    next.mask = BigUint::zero();
                }
                if let Some(slots) = &mut self.working {
                    slots.insert(write.dest, next);
                }
            }
            queue.push(write);
        } else {
            self.apply(write);
        }
    }
}

#[cfg(target_endian = "little")]
#[test]
fn bound_feedback_publishes_settled_values_and_keeps_observed_edges() {
    let source = "`timescale 1ns/1ns
        module Top(output wire [16:0] value,output bit [7:0] edges,output wire [79:0] downstream);
            bit sel;
            always #5 sel=~sel;
            wire [7:0] a,b;
            assign a=sel?b:8'h00;
            assign b=sel?8'hff:a;
            assign value={a,b,a!==b};
            // Cross the small-plan threshold for the assignment cache.
            for (genvar i=0; i<80; i++) begin : follow
                wire x = a[i%8] ^ b[i%8];
                assign downstream[i] = x;
            end
            always @(posedge a[0]) edges=edges+1'b1;
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("bound_feedback.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let program = sim.simulator.backend.direct.as_ref().unwrap();
    let bound = &program.cache.assignments;
    assert!(program.feedback.iter().any(|group| {
        group
            .range
            .clone()
            .any(|i| bound.lane(i).is_some() || bound.observed_lane(i).is_some())
    }));
    let value = sim.signal("value");
    let downstream = sim.signal("downstream");
    let edges = sim.signal("edges");
    for i in 0u64..16 {
        sim.run_until(i * 5 + 1).unwrap();
        let expected = if i % 2 == 1 { 0x1fffeu32 } else { 0 };
        assert_eq!(sim.get_four_state(value), (expected.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(downstream), (0u8.into(), 0u8.into()));
        assert_eq!(
            sim.get_four_state(edges),
            (i.div_ceil(2).into(), 0u8.into())
        );
    }
}

impl Program {
    fn initialize(&mut self, backend: &mut InterpBackend) -> Exec {
        let mut eval = Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: None,
            signed_random: None,
        };
        for actions in self.startup.drain(..) {
            let mut pc = 0;
            let mut back_edges = 0;
            while let Some(action) = actions.get(pc) {
                pc += 1;
                match action {
                    Action::Assign(id, expr) if matches!(expr.op, Op::ReadMemory(..)) => {
                        eval.assign_memory(*id, expr)?
                    }
                    Action::Assign(id, expr) => {
                        let value = eval.expr(expr)?;
                        eval.store(*id, value);
                    }
                    Action::Execute(stmt) | Action::ForceStore(stmt) => {
                        eval.statement(stmt, None)?;
                    }
                    Action::IfFalse(expr, target) => {
                        if !eval.test(expr)? {
                            pc = *target;
                        }
                    }
                    Action::Jump(target) => {
                        if *target < pc {
                            back_edges += 1;
                            if back_edges > 10_000 {
                                return Err(SimulatorErrorCode::DetectedTrueLoopCode(1));
                            }
                        }
                        pc = *target;
                    }
                    _ => return Err(SimulatorErrorCode::InternalError),
                }
            }
        }
        Ok(())
    }

    pub(super) fn comb(&mut self, backend: &mut InterpBackend) -> Exec {
        if let Some(waits) = &self.initial_waits
            && backend.get_as::<u8>(waits.settled) == 0
        {
            return self.first_settle(backend);
        }
        self.settle(backend)
    }

    fn settle(&mut self, backend: &mut InterpBackend) -> Exec {
        if let Some(settle) = &backend.layout.settle {
            let image = backend.memory.as_mut_bytes();
            let offset = settle.flags_offset;
            let flags = &image[offset..offset + settle.partitions];
            self.cache.mark_partitions(
                flags,
                image[offset + celox_design::settle_untracked_flag(settle.partitions)] != 0,
            );
        }
        self.comb_pass(backend)?;
        if self.reactive_comb {
            let mut passes = 0;
            while self.observer.pending(backend) {
                if passes >= 10_000 {
                    return Err(SimulatorErrorCode::DetectedTrueLoopCode(1));
                }
                self.comb_pass(backend)?;
                passes += 1;
            }
        }
        if let Some(settle) = &backend.layout.settle {
            let offset = settle.flags_offset;
            backend.memory.as_mut_bytes()[offset..offset + settle.partitions].fill(0);
        }
        Ok(())
    }

    fn comb_pass(&mut self, backend: &mut InterpBackend) -> Exec {
        if !self.after_initials.is_empty() {
            let ready = self
                .startup_statuses
                .iter()
                .all(|&slot| backend.get_as::<u8>(slot) != 0);
            if !ready {
                self.startup_released = false;
                return self.comb_pass_before_initials(backend);
            }
            if !self.startup_released {
                self.startup_released = true;
                self.cache.invalidate();
            }
        }
        #[cfg(hotspot_jit)]
        if let Some(result) = backend.dispatch_direct(self, EntryKey::Comb) {
            self.cache.invalidate();
            return result;
        }
        let mut eval = Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: None,
            signed_random: None,
        };
        #[cfg(hotspot_jit)]
        let mut evaluated = 0;
        self.cache.begin(&eval.backend.memory);
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
        let use_schedule = self.comb_warmup != 0 || self.cache.has_schedule();
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
        if use_schedule {
            self.cache
                .prepare_schedule(eval.backend, &self.signals, &self.observer, &self.comb);
        }
        let mut groups = self.feedback.iter().enumerate().peekable();
        let mut cursor = 0;
        let end = self.comb.len();
        while cursor < end {
            // Feedback members have no individual compiled entries. A
            // native pass stops at the first pending member, even in the
            // middle of a component. It can pass idle components in one
            // scan with the surrounding drivers.
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            let next = if use_schedule
                && let Some(progress) = self.cache.scheduled(eval.backend, cursor, end)
            {
                let progress = progress?;
                evaluated += progress.processed;
                (progress.cursor < end).then_some(progress.cursor)
            } else {
                self.cache.next(cursor, end)
            };
            #[cfg(not(all(hotspot_jit, target_arch = "x86_64")))]
            let next = self.cache.next(cursor, end);
            let Some(index) = next else {
                break;
            };

            while groups
                .next_if(|(_, group)| group.range.end <= index)
                .is_some()
            {}
            if let Some((id, group)) = groups.next_if(|(_, group)| group.range.start <= index) {
                // Only completed_group retires these bits. A component
                // with hidden state or observable pulses stays pending
                // from the first pass, forcing a settle every time.
                let indexed = self.cache.indexed_group(id);
                #[cfg(hotspot_jit)]
                let compiled = if self.comb_warmup != 0 {
                    eval.sparse_feedback(group, indexed.then_some(&self.cache))
                } else {
                    None
                };
                #[cfg(not(hotspot_jit))]
                let compiled: Option<Exec> = None;
                match compiled {
                    Some(result) => result,
                    None => eval.settle(
                        &self.comb,
                        group,
                        #[cfg(target_endian = "little")]
                        &mut self.cache.assignments,
                    ),
                }?;
                if indexed {
                    self.cache
                        .completed_group(id, group.range.clone(), eval.backend);
                } else {
                    self.cache
                        .refresh_group(group.range.clone(), &eval.backend.memory);
                }
                #[cfg(hotspot_jit)]
                {
                    evaluated += group.range.len();
                }
                cursor = group.range.end;
                continue;
            }
            cursor = index + 1;
            let stmt = &self.comb[index];
            // Count copies as well as expressions toward a native page.
            // Keep each hot expression eligible for its individual JIT
            // entry after warmup, including sparse runs below a page.
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            let warming = self.comb_warmup != 0 && self.cache.record_warmup(index);
            // AArch64 uses the portable per-driver compiler without a
            // scalar page warmup. Bound expressions must still reach it.
            #[cfg(all(hotspot_jit, target_arch = "aarch64", target_endian = "little"))]
            let warming = false;
            #[cfg(all(hotspot_jit, target_endian = "little"))]
            let allow_expression =
                warming || self.comb_warmup == 0 || eval.backend.hotspots.is_none();
            #[cfg(all(target_endian = "little", not(hotspot_jit)))]
            let allow_expression = true;
            let bound = self.cache.run_bound(
                index,
                #[cfg(target_endian = "little")]
                allow_expression,
                eval.backend,
            );
            // A bound expression has no dynamic memory access. During
            // the first few visits it can run without touching its AST
            // or the individual compiler's dispatch table.
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            if warming && !bound && self.cache.assignments.run(index, &mut eval) {
                self.cache.completed(index, eval.backend);
                evaluated += 1;
                continue;
            }
            if !bound {
                if self.cache.unchanged_memory(index, stmt, &mut eval)? {
                    continue;
                }
                #[cfg(hotspot_jit)]
                if self.comb_warmup != 0
                    && let Some(result) = eval.sparse_driver(index, stmt)
                {
                    result?;
                    #[cfg(target_arch = "x86_64")]
                    self.cache.link_driver(index);
                    self.cache.completed(index, eval.backend);
                    evaluated += 1;
                    continue;
                }
                #[cfg(target_endian = "little")]
                let assigned = self.cache.assignments.run(index, &mut eval);
                #[cfg(not(target_endian = "little"))]
                let assigned = false;
                if !assigned && !eval.combinational(index, stmt)? {
                    self.cache.unchanged(index);
                    continue;
                }
            }
            #[cfg(hotspot_jit)]
            {
                evaluated += 1;
            }
            if !bound {
                self.cache.completed(index, eval.backend);
            }
        }
        #[cfg(hotspot_jit)]
        jit::account_comb_pass(&mut self.comb_warmup, self.comb.len(), evaluated);
        Ok(())
    }

    #[cold]
    fn comb_pass_before_initials(&mut self, backend: &mut InterpBackend) -> Exec {
        let mut eval = Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: None,
            signed_random: None,
        };
        let mut groups = self.feedback.iter().peekable();
        let mut cursor = 0;
        let end = self.comb.len();
        while cursor < end {
            while groups.next_if(|group| group.range.end <= cursor).is_some() {}
            if let Some(group) = groups.next_if(|group| group.range.start <= cursor) {
                if !self.after_initials[group.range.clone()]
                    .iter()
                    .any(|&gated| gated)
                {
                    eval.settle(
                        &self.comb,
                        group,
                        #[cfg(target_endian = "little")]
                        &mut self.cache.assignments,
                    )?;
                }
                cursor = group.range.end;
                continue;
            }
            if !self.after_initials[cursor] {
                eval.combinational(cursor, &self.comb[cursor])?;
            }
            cursor += 1;
        }
        Ok(())
    }
}

const FEEDBACK_LIMIT: u16 = 10_000;

// A component converges when a complete pass leaves every signal
// unchanged. Intermediate writes can cancel out within one pass.
#[test]
fn feedback_words_ignore_padding_but_keep_the_top_mask_bit() {
    // Deliberately unaligned start and a 17-byte distance to the mask.
    let signal = SignalSlot {
        offset: 3,
        width: 129,
        is_4state: true,
        array_layout: None,
    };
    let tail = SignalSlot {
        offset: 37,
        width: 3,
        is_4state: false,
        array_layout: None,
    };
    let signals = [tail, signal];
    let samples = |m: &[u64], four| feedback_words(m, four, &signals, &[1, 0]).collect::<Vec<_>>();
    let mut memory = [u64::MAX; 6];
    assert_eq!(
        samples(&memory, true),
        [(u64::MAX, u64::MAX), (u64::MAX, u64::MAX), (1, 1), (7, 0),]
    );
    let saved = samples(&memory, true);
    for x in [19, 36] {
        memory_bytes(&mut memory)[x] = 1;
    }
    assert_eq!(samples(&memory, true), saved);
    let known = samples(&memory, false);
    memory_bytes(&mut memory)[36] = 0;
    assert_eq!(samples(&memory, false), known);
    assert_eq!(samples(&memory, true)[2], (1, 0));
    memory_bytes(&mut memory)[19] = 0;
    assert_eq!(samples(&memory, false)[2], (0, 0));
    assert_eq!(samples(&memory, true)[3], (7, 0));
}

// A feedback component compares a fixed sequence of fields on every
// pass. Keep packed values as consecutive words of the two logic planes.
// Read only declared bits, even if a plane ends partway through a byte.
fn feedback_words<'a>(
    image: &'a [u64],
    four: bool,
    signals: &'a [SignalSlot],
    indices: &'a [usize],
) -> impl Iterator<Item = (u64, u64)> + 'a {
    indices.iter().flat_map(move |&i| {
        let signal = signals[i];
        let plane = get_byte_size(signal.width);
        (0..signal.width).step_by(64).map(move |start| {
            let width = 64.min(signal.width - start);
            let at = signal.offset + start / 8;
            let data = read_lane_plane(image, at, 0, width);
            let mask = if four && signal.is_4state {
                read_lane_plane(image, at + plane, 0, width)
            } else {
                0
            };
            (data, mask)
        })
    })
}

#[derive(Default)]
struct FeedbackState {
    words: Vec<(u64, u64)>,
    saved: Vec<SampledValue>,
    remaining: u16,
}

impl FeedbackState {
    fn snapshot(&mut self, eval: &mut Eval<'_>, signals: &[usize]) {
        self.saved.clear();
        self.words.clear();
        if eval.references.is_empty()
            && eval.working.is_none()
            && signals
                .iter()
                .all(|&i| eval.signals[i].array_layout.is_none())
        {
            self.words.extend(feedback_words(
                eval.backend.memory.as_slice(),
                eval.backend.four_state,
                eval.signals,
                signals,
            ));
        } else {
            // Indirect references, staged values and strided objects
            // must be sampled through their logical signal views.
            self.saved
                .extend(signals.iter().map(|&i| eval.feedback_value(i)));
        }
    }

    fn start(&mut self, eval: &mut Eval<'_>, signals: &[usize]) {
        self.remaining = FEEDBACK_LIMIT;
        self.snapshot(eval, signals);
    }

    fn repeat(&mut self, eval: &mut Eval<'_>, signals: &[usize]) -> Exec<bool> {
        let unchanged = if self.words.is_empty() {
            signals
                .iter()
                .zip(&self.saved)
                .all(|(&i, v)| eval.feedback_value(i) == *v)
        } else {
            feedback_words(
                eval.backend.memory.as_slice(),
                eval.backend.four_state,
                eval.signals,
                signals,
            )
            .eq(self.words.iter().copied())
        };
        if unchanged {
            return Ok(false);
        }
        self.remaining -= 1;
        if self.remaining == 0 {
            return Err(SimulatorErrorCode::DetectedTrueLoopCode(1));
        }
        self.snapshot(eval, signals);
        Ok(true)
    }
}

impl Eval<'_> {
    fn feedback_value(&mut self, i: usize) -> SampledValue {
        #[cfg(target_endian = "little")]
        if let Some((bits, mask)) = self.lane_bits(i, 0, self.signals[i].width) {
            return SampledValue::Word(bits, mask);
        }
        SampledValue::Wide(self.read(i))
    }

    fn settle(
        &mut self,
        body: &[Stmt],
        group: &celox_frontend_core::direct::Feedback,
        #[cfg(target_endian = "little")] assignments: &mut scalar::Assignments,
    ) -> Exec {
        let mut state = FeedbackState::default();
        state.start(self, &group.signals);
        loop {
            for i in group.range.clone() {
                // Bound expressions can write the intermediate image, including
                // observer edges. Publish changes to dependents only once the
                // whole component converges. Sensitive drivers never bind.
                #[cfg(target_endian = "little")]
                if assignments.run(i, self) {
                    continue;
                }
                self.combinational(i, &body[i])?;
            }
            if !state.repeat(self, &group.signals)? {
                return Ok(());
            }
        }
    }

    fn combinational(&mut self, index: usize, s: &Stmt) -> Exec<bool> {
        if self.observer.changed(self.backend, index) {
            self.statement(s, None)?;
            // Writes within the block cannot wake the block itself.
            if s.disarms_during_execution() {
                self.observer.changed(self.backend, index);
            }
            return Ok(true);
        }
        Ok(false)
    }
}

impl Program {
    pub(super) fn transition(&mut self, backend: &mut InterpBackend, id: usize) -> Exec {
        if self.domains[id].sampled != ClockSample::Idle {
            // Preserve older outstanding samples and publish them in order.
            self.sample(backend, id)?;
        } else {
            #[cfg(hotspot_jit)]
            if let Some(result) = backend.dispatch_direct(self, EntryKey::EvalApply(id)) {
                self.cache.sample(id);
                self.cache.domain(id);
                return result;
            }
            // Until the transition is ready, execute the direct statements.
            // Calling sample here could queue a second, split plan between
            // submitting a combined plan and installing its code.
            self.domains[id].sampled = ClockSample::Writes;
            self.sample_body(backend, id)?;
        }
        self.publish(backend, id)
    }

    pub(super) fn sample(&mut self, backend: &mut InterpBackend, id: usize) -> Exec {
        let domain = &mut self.domains[id];
        // The timed scheduler publishes every edge, even if a second
        // sample superseded it before the NBA region. An untimed host
        // may combine several samples in a single publication instead.
        if backend.emit_triggers && domain.sampled != ClockSample::Idle {
            let prior = match domain.sampled {
                ClockSample::Idle => unreachable!(),
                ClockSample::Writes => Batch::Writes(std::mem::take(&mut domain.pending)),
                // An older edge can be published after any destination
                // has changed. Preserve its skipped groups as well.
                ClockSample::Retained => {
                    Batch::Writes(domain.retained.iter().flatten().cloned().collect())
                }
                #[cfg(hotspot_jit)]
                ClockSample::Native => Batch::Native(domain.edge.as_ref().unwrap().save(backend)),
            };
            domain.superseded.push_back(prior);
        }
        domain.sampled = ClockSample::Writes;
        #[cfg(hotspot_jit)]
        if let Some(result) = backend.sample_direct(self, id) {
            self.cache.sample(id);
            return result;
        }
        self.sample_body(backend, id)
    }

    fn sample_body(&mut self, backend: &mut InterpBackend, id: usize) -> Exec {
        let mut eval = Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: None,
            signed_random: None,
        };
        let domain = &mut self.domains[id];
        let count = domain.body.len().div_ceil(comb_cache::GROUP);
        if domain.superseded.is_empty()
            && domain.pending.is_empty()
            && let Some(groups) = self.cache.sample_groups(id, &eval.backend.memory, count)
        {
            if domain.retained.is_empty() {
                domain.retained.resize_with(count, Vec::new);
            }
            for i in groups {
                let writes = &mut domain.retained[i];
                writes.clear();
                let start = i * comb_cache::GROUP;
                let end = (start + comb_cache::GROUP).min(domain.body.len());
                for s in &domain.body[start..end] {
                    eval.statement(s, Some(writes))?;
                }
            }
            domain.sampled = ClockSample::Retained;
        } else {
            for s in domain.body.iter() {
                eval.statement(s, Some(&mut domain.pending))?;
            }
        }
        // Record blocking writes after the mask selection has flushed
        // earlier changes, just as a compiled sample does.
        self.cache.sample(id);
        Ok(())
    }

    pub(super) fn publish(&mut self, backend: &mut InterpBackend, id: usize) -> Exec {
        let domain = &mut self.domains[id];
        let older = domain.superseded.pop_front();
        let retained = older.is_none() && domain.sampled == ClockSample::Retained;
        #[cfg(hotspot_jit)]
        if let Some(Batch::Native(mut saved)) = older {
            return domain
                .edge
                .as_ref()
                .unwrap()
                .publish(backend, &mut self.cache, id, &mut saved);
        }
        if older.is_none() {
            #[cfg(hotspot_jit)]
            let native = domain.sampled == ClockSample::Native;
            domain.sampled = ClockSample::Idle;
            #[cfg(hotspot_jit)]
            if native {
                return domain.edge.as_ref().unwrap().publish(
                    backend,
                    &mut self.cache,
                    id,
                    &mut [],
                );
            }
        }
        let mut eval = Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: None,
            signed_random: None,
        };
        if retained {
            for i in self
                .cache
                .publish_groups(id, &eval.backend.memory, domain.retained.len())
            {
                for write in &domain.retained[i] {
                    eval.apply(write.clone());
                }
            }
            return Ok(());
        }
        self.cache.domain(id);
        if let Some(Batch::Writes(batch)) = older {
            for write in batch {
                eval.apply(write);
            }
        } else {
            for write in domain.pending.drain(..) {
                eval.apply(write);
            }
        }
        Ok(())
    }

    pub(super) fn rearms_first_wait(&self, index: usize) -> bool {
        self.kernels
            .get(index)
            .is_some_and(Kernel::rearms_first_wait)
    }

    pub(super) fn rearms_after_initial_delay(&self, index: usize) -> bool {
        self.kernels
            .get(index)
            .and_then(Kernel::delayed_wait)
            .is_some()
    }

    pub(super) fn explicit_probe(&self, index: usize, resume: u32) -> bool {
        let Some(kernel) = self.kernels.get(index) else {
            return false;
        };
        let action = kernel
            .continuations
            .get(resume as usize)
            .and_then(|pc| pc.checked_sub(1))
            .and_then(|pc| kernel.process.actions.get(pc));
        matches!(action, Some(Action::Probe(_, expr)) if comb_cache::explicit_probe(expr))
    }

    pub(super) fn active_writes(&self, index: usize) -> Option<Vec<SignalSlot>> {
        // The scheduler also needs to cover the effects of host requests
        // and local allocation before the process resumes.
        if self
            .kernels
            .get(index)?
            .process
            .actions
            .iter()
            .any(|a| matches!(a, Action::Host(_) | Action::Local(_)))
        {
            return None;
        }
        self.kernel_writes(index)
    }

    // The direct cache tracks writes of the kernel itself. A host request
    // returns control to the scheduler with the program reinstalled in
    // the backend. Its subsequent writes go through the host barriers.
    fn kernel_writes(&self, index: usize) -> Option<Vec<SignalSlot>> {
        let process = &self.kernels.get(index)?.process;
        if process.program.is_some() {
            return None;
        }
        let mut writes = comb_cache::kernel_outputs(&process.actions, &self.functions)?;
        writes.sort_unstable();
        writes.dedup();
        let writes = writes.into_iter().map(|i| self.signals[i]).collect();
        Some(writes)
    }

    fn process_eval<'a>(&'a self, backend: &'a mut InterpBackend, k: &Kernel) -> Eval<'a> {
        Eval {
            index_values: Vec::new(),
            fixed_source: None,
            depth: 0,
            references: Vec::new(),
            backend,
            signals: &self.signals,
            functions: &self.functions,
            sites: &self.sites,
            observer: &self.observer,
            time: self.time,
            working: None,
            random: k.random,
            signed_random: k.signed_random,
        }
    }

    pub(super) fn process(&mut self, backend: &mut InterpBackend, index: usize) -> Exec {
        self.cache.process(index);
        if let Some(waits) = &self.initial_waits
            && let Some(kernel) = self.kernels.get(index)
            && backend.get_as::<u32>(kernel.resume) == 0
        {
            waits.enter(backend, index, kernel.resume);
        }
        #[cfg(hotspot_jit)]
        if let Some(result) = backend.dispatch_direct(self, EntryKey::Process(index)) {
            return result;
        }
        if index >= self.kernels.len() {
            let (result, expr) = self
                .expressions
                .get(index - self.kernels.len())
                .ok_or(SimulatorErrorCode::InternalError)?;
            let mut eval = Eval {
                index_values: Vec::new(),
                fixed_source: None,
                depth: 0,
                references: Vec::new(),
                backend,
                signals: &self.signals,
                functions: &self.functions,
                sites: &self.sites,
                observer: &self.observer,
                time: self.time,
                working: None,
                random: None,
                signed_random: None,
            };
            let value = eval.expr(expr)?;
            eval.store_signal(*result, value);
            return Ok(());
        }
        let k = self
            .kernels
            .get(index)
            .ok_or(SimulatorErrorCode::InternalError)?;
        let resume = backend.get_as::<u32>(k.resume) as usize;
        let mut pc = if resume < k.continuations.len() {
            k.continuations[resume]
        } else {
            // Backward jumps only yield for the time-slot budget. These
            // resumes follow the ordinary suspension points.
            *k.loop_entries
                .get(resume - k.continuations.len())
                .ok_or(SimulatorErrorCode::InternalError)?
        };
        let mut eval = self.process_eval(backend, k);
        if pc > 0
            && let Action::Probe(i, expr) = &k.process.actions[pc - 1]
        {
            let value = eval.expr(expr)?;
            eval.store_signal(eval.signals[*i], value);
            eval.backend.set(k.status, ProcessStatus::EventProbe.code());
            return Ok(());
        }
        // Inline sites suspend *before* the RHS to flush a previous
        // update. queue_nba has just cleared the flag, so re-enter the site.
        if pc > 0
            && k.nonblocking
                .get(&(pc - 1))
                .is_some_and(|nba| nba.pending.is_some())
        {
            pc -= 1;
        }
        let mut iterations = k
            .loop_count
            .map_or(0, |s| u32::from(eval.backend.get_as::<u16>(s)));
        let status = loop {
            let Some(action) = k.process.actions.get(pc) else {
                if k.process.repeats && pc == k.process.actions.len() {
                    iterations += 1;
                    if iterations == 1 << 16 {
                        eval.backend.set(k.resume, 0u32);
                        break ProcessStatus::Yield;
                    }
                    pc = 0;
                    continue;
                }
                break ProcessStatus::Done;
            };
            pc += 1;
            match action {
                Action::Eval(expr) => {
                    eval.expr(expr)?;
                }
                Action::Assign(i, expr) if matches!(expr.op, Op::ReadMemory(..)) => {
                    eval.assign_memory(*i, expr)?
                }
                Action::Assign(i, expr) => {
                    let value = eval.expr(expr)?;
                    eval.store(*i, value);
                }
                // This is the baseline of the following wait, not an
                // occurrence. Only the continuous driver publishes changes.
                Action::Sample(i, expr) | Action::Probe(i, expr) => {
                    let value = eval.expr(expr)?;
                    eval.store_signal(eval.signals[*i], value);
                }
                Action::NewEvent(i) => {
                    let handle = eval.backend.heap.new_event();
                    eval.store(*i, SIRValue::new(handle));
                }
                Action::Host(request) => {
                    let next = k.entry(pc);
                    eval.backend.set(k.resume, next as u32);
                    eval.backend.set(k.delay, *request);
                    break ProcessStatus::HostRequest;
                }
                Action::Yield
                | Action::PublishOutput
                | Action::DeferActive
                | Action::AssertionRegion { .. } => {
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    break match action {
                        Action::DeferActive => ProcessStatus::DeferActive,
                        Action::AssertionRegion { reactive: true } => {
                            ProcessStatus::AssertionReactive
                        }
                        Action::AssertionRegion { reactive: false } => {
                            ProcessStatus::AssertionObserved
                        }
                        Action::PublishOutput => ProcessStatus::PublishOutput,
                        _ => ProcessStatus::Yield,
                    };
                }
                Action::Execute(stmt) | Action::ForceStore(stmt) => {
                    eval.statement(stmt, None)?;
                }
                Action::Postponed(end) => pc = *end,
                Action::EndPostponed => break ProcessStatus::EventProbe,
                Action::EndChild => break ProcessStatus::Done,
                Action::Fork {
                    count,
                    join,
                    unseeded,
                } => {
                    let first = k.entry(pc) as u32;
                    let mode = celox_frontend_core::process::fork_mode(*join, *unseeded);
                    let word = u64::from(first & 0xffff) | (u64::from(*count) << 16) | (mode << 32);
                    eval.backend.set(k.resume, first + u32::from(*count));
                    eval.backend.set(k.delay, word);
                    break if *join == celox_design::ForkJoin::Arm {
                        ProcessStatus::Arm
                    } else {
                        ProcessStatus::Fork
                    };
                }
                Action::EnterCall(_) => {
                    eval.backend.set(k.resume, k.entry(pc + 1) as u32);
                    eval.backend.set(k.delay, k.entry(pc) as u64);
                    break ProcessStatus::EnterCall;
                }
                Action::ReturnCall => break ProcessStatus::ReturnCall,
                Action::LeaveCall => {
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    break ProcessStatus::LeaveCall;
                }
                Action::Local(_) | Action::WaitFork | Action::DisableFork => {
                    let next = k.entry(pc);
                    eval.backend.set(k.resume, next as u32);
                    break match action {
                        Action::Local(i) => {
                            eval.backend.set(k.delay, *i as u64);
                            ProcessStatus::Local
                        }
                        Action::WaitFork => ProcessStatus::WaitFork,
                        _ => ProcessStatus::DisableFork,
                    };
                }
                Action::Stop => {
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    break ProcessStatus::Stop;
                }
                Action::Finish => break ProcessStatus::Finish,
                Action::Exit => break ProcessStatus::Exit,
                Action::Testbench(_) => {
                    // The only suspensions of a callable are its host calls.
                    let next = k.entry(pc);
                    eval.backend.set(k.resume, next as u32);
                    let encoded =
                        celox_design::HostRequestKind::Testbench.encode((next - 1) as u32);
                    eval.backend.set(k.delay, encoded);
                    break ProcessStatus::HostRequest;
                }
                Action::Nonblocking(..) => {
                    let nba = &k.nonblocking[&(pc - 1)];
                    if !eval.stage_nba(action, nba)? {
                        continue;
                    }
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    eval.backend.set(k.delay, nba.site as u64);
                    break ProcessStatus::Nba;
                }
                Action::Pause(duration, inactive) => {
                    let amount = eval.delay_ticks(duration)?;
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    eval.backend.set(k.delay, amount);
                    break if *inactive {
                        ProcessStatus::InactiveDelay
                    } else {
                        ProcessStatus::Delay
                    };
                }
                Action::Wait(site) | Action::LevelWait(site) | Action::Pending(site) => {
                    let mut word = *site as u64;
                    if !matches!(action, Action::Wait(_)) {
                        word |= celox_design::PROCESS_LEVEL_WAIT;
                    }
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    eval.backend.set(k.delay, word);
                    break if matches!(action, Action::Pending(_)) {
                        ProcessStatus::Pending
                    } else {
                        ProcessStatus::Wait
                    };
                }
                Action::Delay(amount) => {
                    eval.backend.set(k.resume, k.entry(pc) as u32);
                    eval.backend.set(k.delay, *amount);
                    break ProcessStatus::InactiveDelay;
                }
                Action::IfFalse(e, target) => {
                    if let Some(count) = eval.memory_loop(
                        &k.process.actions,
                        pc - 1,
                        *target,
                        (1 << 16) - iterations,
                    ) {
                        iterations += count - 1;
                        pc = *target - 1;
                    } else if !eval.test(e)? {
                        pc = *target;
                    }
                }
                Action::Jump(target) => {
                    if *target < pc {
                        iterations += 1;
                    }
                    if iterations == 1 << 16 {
                        let i = k
                            .loop_entries
                            .iter()
                            .position(|entry| entry == target)
                            .ok_or(SimulatorErrorCode::InternalError)?;
                        eval.backend
                            .set(k.resume, (k.continuations.len() + i) as u32);
                        break ProcessStatus::Yield;
                    }
                    pc = *target;
                }
                Action::Emit(site, exprs) => {
                    eval.emit(*site, exprs)?;
                    if self.sites[*site].0 == RuntimeEventKind::Finish {
                        break ProcessStatus::Finish;
                    }
                }
            }
        };
        if let Some(slot) = k.loop_count {
            eval.backend.set(slot, iterations as u16);
        }
        eval.backend.set(k.status, status.code());
        Ok(())
    }
}

#[test]
fn wide_fields_replace_both_planes_without_touching_neighboring_bits() {
    let array = SignalSlot {
        offset: 3,
        width: 3 * 284,
        is_4state: true,
        array_layout: Some(SignalArrayLayout {
            element_width: 284,
            element_count: 3,
            element_stride: 40,
            plane_size: 128,
        }),
    };
    assert!(locate_field(array, 284 - 69, 71).is_none());
    let data = low_mask(118) ^ (low_mask(52) << 33usize);
    let unknown = (low_mask(67) << 51usize) ^ low_mask(15);
    let value = SampledValue::Wide(SIRValue::new_four_state(data.clone(), unknown.clone()));
    for masked in [false, true] {
        for width in [65, 71, 127, 128, 129, 142, 190] {
            for bit in [0, 1, 7, 8, 31, 63, 64, 71, 284 - width] {
                let (signal, offset, plane) = locate_field(array, 284 + bit, width).unwrap();
                assert_eq!((signal.offset, offset, plane), (43, bit, 128));
                let mut memory = [0xa5; 264];
                value.write_field(
                    &mut memory[signal.offset..],
                    offset,
                    width,
                    masked.then_some(plane),
                );
                let mut expected = [0xa5; 264];
                for i in 0..width {
                    let pos = bit + i;
                    let mask = 1u8 << (pos % 8);
                    let byte = 43 + pos / 8;
                    let mut set = |index: usize, b: bool| {
                        expected[index] = (expected[index] & !mask) | if b { mask } else { 0 };
                    };
                    let x = unknown.bit(i as u64);
                    set(byte, data.bit(i as u64) && (masked || !x));
                    if masked {
                        set(byte + 128, x);
                    }
                }
                assert_eq!(memory, expected, "{bit} {width} {masked}");
            }
        }
    }
}

#[test]
fn returning_recursive_calls_charge_the_slot_budget() {
    // Bound the source loop too, so a missing scheduler charge gives
    // a test failure instead of hanging this test.
    let source = r#"
        module Top(output int count);
            task automatic visit(input int n);
                if (n) visit(n - 1);
                else count++;
            endtask
            initial repeat (32) visit(1);
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("call_budget.sv"))],
        "Top",
    )
    .build_interpreter()
    .unwrap();
    sim.state.set_slot_budgets(256, 20);
    let error = sim.run_until(0).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("does not suspend within one time slot"),
        "{error}"
    );
}
