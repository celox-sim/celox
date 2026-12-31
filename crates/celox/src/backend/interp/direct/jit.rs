//! Compile from the same signal indices, continuation numbers and event
//! order used by the direct interpreter. Only the JIT consumes these units.
//! Stateful kernels use linked runtime services from generated control flow.
#[cfg(target_arch = "x86_64")]
mod driver;
#[cfg(target_arch = "x86_64")]
mod warmup;
#[cfg(target_arch = "x86_64")]
pub(super) use driver::bind;
#[cfg(target_arch = "x86_64")]
pub(super) use warmup::Transitions;
mod containers;
mod memory;
mod services;
mod updates;
use super::*;
use crate::ir::{ExecutionUnit, RegisterId, SirProgram};
use celox_frontend_core::direct::{Function, FunctionStep, Invocation, LoopTest};
use celox_sir::{SIRBuilder, SIRInstruction as I, SIROffset::Static, SIRTerminator as Term};
use services::{Service, Services};

type Unit = ExecutionUnit<RegionedAbsoluteAddr>;
type Schedule = celox_design::schedule::ScheduleModel<AbsoluteAddr>;

// Large direct schedulers batch drivers and can run the entire batch on
// each settle, just like standalone Comb. Wait for sustained work before
// replacing the sparse interpreter. Individual kernels can compile earlier.
const FULL_COMB_PASSES: usize = 2048;

pub(super) fn comb_warmup(drivers: usize) -> usize {
    // Batching depends on the number of drivers. Even one clocked
    // process can trigger settles over thousands of mostly idle drivers.
    if drivers >= 4096 {
        drivers.saturating_mul(FULL_COMB_PASSES)
    } else {
        0
    }
}

#[inline]
pub(super) fn account_comb_pass(remaining: &mut usize, drivers: usize, evaluated: usize) {
    if *remaining == 0 {
        return;
    }
    // Count only work in excess of 1/16 of the drivers. Sparse rounds
    // repay earlier bursts so isolated dense passes cannot force promotion.
    let threshold = drivers.div_ceil(16);
    if evaluated >= threshold {
        *remaining = remaining.saturating_sub(evaluated - threshold);
    } else {
        *remaining = remaining
            .saturating_add(threshold - evaluated)
            .min(drivers.saturating_mul(FULL_COMB_PASSES));
    }
}

pub(super) struct Source {
    /// A separate compiler owns the whole-design scheduler for this image.
    native_pending: bool,
    service_slot: AbsoluteAddr,
    wait_flags: HashMap<usize, AbsoluteAddr>,
    addresses: Vec<AbsoluteAddr>,
    shadows: Vec<Vec<AbsoluteAddr>>,
    #[cfg(target_arch = "x86_64")]
    pub(super) masks: Vec<Vec<AbsoluteAddr>>,
    pub(super) counters: HashMap<usize, AbsoluteAddr>,
    pub(super) gates: HashMap<usize, observer::Sensitivity<AbsoluteAddr>>,
    pub(super) slices: HashMap<AbsoluteAddr, Vec<observer::SliceCounter<AbsoluteAddr>>>,
    pub(super) watches:
        HashMap<AbsoluteAddr, celox_frontend_core::watch::WatchCode<RegionedAbsoluteAddr>>,
}

pub(crate) enum Compilation {
    Pending(std::sync::mpsc::Receiver<Units>),
    Ready(Units),
}

use crate::backend::native::backend::HotspotCode;

// A pair is installed once, after both halves are ready. The sparse
// scheduler can promote combinational work without replacing an edge
// or its private shadow layout.
pub(super) struct Edge {
    #[cfg(target_arch = "x86_64")]
    masked: bool,
    sample: Arc<HotspotCode>,
    publish: Arc<HotspotCode>,
    slots: Arc<Vec<AbsoluteAddr>>,
}

// Only a second sample before publication needs a private copy.
pub(super) type Saved = Vec<(SignalSlot, BigUint, BigUint)>;

impl Edge {
    pub(super) fn save(&self, backend: &InterpBackend) -> Saved {
        self.slots
            .iter()
            .map(|addr| {
                let slot = backend.resolve_signal(addr);
                let (data, mask) = backend.get_four_state(slot);
                (slot, data, mask)
            })
            .collect()
    }

    pub(super) fn publish(
        &self,
        backend: &mut InterpBackend,
        cache: &mut comb_cache::Cache,
        id: usize,
        saved: &mut [(SignalSlot, BigUint, BigUint)],
    ) -> Exec {
        #[cfg(target_arch = "x86_64")]
        if self.masked {
            if !cache.publish_mask(id, &mut backend.memory, !saved.is_empty()) {
                return Ok(());
            }
        } else {
            cache.domain(id);
        }
        #[cfg(not(target_arch = "x86_64"))]
        cache.domain(id);
        for (slot, data, mask) in saved.iter_mut() {
            let newer = backend.get_four_state(*slot);
            backend.set_four_state(*slot, std::mem::take(data), std::mem::take(mask));
            (*data, *mask) = newer;
        }
        if let Some(runtime) = &mut backend.hotspots {
            runtime.run_cached(backend.memory.len_words() * 8);
        }
        let result = self.publish.run(backend.memory.as_mut_slice());
        for (slot, data, mask) in saved {
            backend.set_four_state(*slot, std::mem::take(data), std::mem::take(mask));
        }
        result
    }
}

/// Keep the immutable, already bound design on large simulators. Lower
/// only live entries until sustained dense activity justifies the cost of
/// building the whole scheduler. There is at most one plan in flight.
struct Sparse {
    job: Arc<Job>,
    requested: crate::HashSet<EntryKey>,
    #[cfg(target_arch = "x86_64")]
    tried_scalar: crate::HashSet<EntryKey>,
    #[cfg(target_arch = "x86_64")]
    warmup: warmup::Entries,
    pending: Option<std::sync::mpsc::Receiver<Units>>,
}

#[cfg(target_arch = "x86_64")]
#[derive(Default)]
enum Staged {
    #[default]
    Cold,
    Ineligible,
    Ready(Arc<HotspotCode>),
    // Also writes blocking destinations. Only the independent ready
    // group has ruled out waking another process or triggering a domain.
    GroupOnly(Arc<HotspotCode>),
}

struct ProcessEntry {
    #[cfg(target_arch = "x86_64")]
    nba_loop: bool,
    // The scalar emitter only produces plain waits and sampled
    // assertions. Other entries can suspend at a host boundary.
    #[cfg(target_arch = "x86_64")]
    scalar: bool,
    code: Arc<HotspotCode>,
    #[cfg(target_arch = "x86_64")]
    assertion: Option<driver::Assertion>,
}

// The delay slot is private, two-state and zero at this event control.
// A staged entry borrows it for the site mask. Restore it before any
// scheduler observation, just as for a single process.
#[cfg(target_arch = "x86_64")]
fn take_staged_sites(memory: &mut MemoryImage, delay: SignalSlot) -> u64 {
    let bits = read_lane_plane(
        memory.as_slice(),
        delay.offset,
        0,
        celox_design::PROCESS_DELAY_WIDTH,
    );
    if bits != 0 {
        memory.write_bytes(delay.offset, &0u64.to_le_bytes());
    }
    bits
}

#[cfg(target_arch = "x86_64")]
impl Kernel {
    fn at_staged_wait(&self, image: &[u64]) -> bool {
        read_lane_plane(image, self.resume.offset, 0, self.resume.width) == 1
            && read_lane_plane(
                image,
                self.status.offset,
                0,
                celox_design::PROCESS_STATUS_WIDTH,
            ) == u64::from(ProcessStatus::Wait.code())
            && read_lane_plane(
                image,
                self.delay.offset,
                0,
                celox_design::PROCESS_DELAY_WIDTH,
            ) == 0
    }

    // Every continuation either yields an NBA or returns to the same
    // event wait. Back edges keep the compiled loop counter and guard.
    // The scheduler separately verifies that the writes are independent.
    fn nba_loop(&self) -> bool {
        let p = &self.process;
        if !p.repeats
            || p.waits.len() != 1
            || p.program.is_some()
            || p.frame.is_some()
            || p.assertion
            || p.deadline.is_some()
            || p.kind != celox_design::ProcessKind::Regular
            || self.nonblocking.is_empty()
        {
            return false;
        }
        let mut waited = false;
        for action in &p.actions {
            match action {
                Action::Wait(0) if !waited => waited = true,
                Action::Sample(..) => {}
                Action::Assign(..)
                | Action::IfFalse(..)
                | Action::Jump(_)
                | Action::Nonblocking(_, _, _, _, Sample::Fixed(0), None, None)
                    if waited => {}
                _ => return false,
            }
        }
        waited
    }
}

#[cfg(target_arch = "x86_64")]
impl ProcessEntry {
    #[inline]
    fn step(&self, memory: &mut MemoryImage) -> driver::AssertionStep {
        self.assertion
            .as_ref()
            .map_or(driver::AssertionStep::Run, |a| a.step(memory))
    }

    // The fixed yields write only private control slots. General code
    // retains the regular write barrier. A pending report must stop
    // the group before any later process can run.
    #[inline]
    fn run_scalar(
        &self,
        memory: &mut MemoryImage,
        program: &mut Program,
        id: usize,
        calls: &mut u64,
    ) -> Option<Exec> {
        if !self.scalar {
            return None;
        }
        match self.step(memory) {
            driver::AssertionStep::Report => None,
            driver::AssertionStep::Yielded => Some(Ok(())),
            driver::AssertionStep::Run => {
                *calls += 1;
                program.cache.process(id);
                Some(self.code.run(memory.as_mut_slice()))
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Program {
    // Read report operands at the Reactive invocation. A fatal report
    // must unwind before the native entry writes its next wait.
    #[cold]
    fn report_failure(&self, backend: &mut InterpBackend, id: usize, code: &HotspotCode) -> Exec {
        let k = &self.kernels[id];
        let Some(Action::Emit(site, exprs)) = k.process.actions.last() else {
            return Err(SimulatorErrorCode::InternalError);
        };
        self.process_eval(backend, k).emit(*site, exprs)?;
        code.run(backend.memory.as_mut_slice())
    }
}

#[derive(Default)]
pub(crate) struct Units {
    sparse: Option<Box<Sparse>>,
    #[cfg(target_arch = "x86_64")]
    staged: Vec<Staged>,
    #[cfg(all(test, target_arch = "x86_64"))]
    staged_calls: usize,
    // Only entries with no linked service table can run directly. Their
    // mapping and state requirements are immutable after publication.
    processes: Vec<Option<ProcessEntry>>,
    #[cfg(all(test, target_arch = "x86_64"))]
    nba_resumptions: usize,
    #[cfg(all(test, target_arch = "x86_64"))]
    scalar_processes: usize,
    #[cfg(all(test, target_arch = "x86_64"))]
    grouped_calls: usize,
    #[cfg(all(test, target_arch = "x86_64"))]
    scalar_edges: usize,
    paired: HashMap<usize, Arc<Vec<AbsoluteAddr>>>,
    services: std::collections::BTreeMap<EntryKey, Arc<Services>>,
    groups: std::collections::BTreeMap<EntryKey, DirectGroup>,
    shared_inputs: Option<Arc<LaidOutProgram>>,
    schedule: Option<Box<Schedule>>,
    pending_scheduler: Option<Arc<LaidOutProgram>>,
}

// A dense direct plan and its independent entry points use the same
// inputs. Keep one copy until the compiler has finished with the plan.
#[derive(Clone)]
enum DirectGroup {
    Owned(Vec<Unit>),
    Observe,
    Event(AbsoluteAddr, UpdateEntry),
    Process(usize),
}

impl DirectGroup {
    fn materialize(self, program: Option<&SirProgram>) -> Vec<Unit> {
        match self {
            Self::Owned(units) => units,
            Self::Process(id) => vec![program.expect("scheduled process").processes[id].clone()],
            Self::Observe => program
                .expect("scheduled observation")
                .updates
                .observe
                .clone(),
            Self::Event(signal, phase) => program
                .expect("scheduled event")
                .updates
                .at(&signal, phase)
                .expect("event input")
                .clone(),
        }
    }
}

// Static root procedures can keep their private slots in the image. A
// host request by itself does not require saving a separate activation.
// Keep every frame that can be shared by a child or used by a wait probe.
pub(super) fn bind_static_frames(schema: &mut RuntimeSchema<AbsoluteAddr>, kernels: &[Kernel]) {
    let shared =
        crate::scheduler::shared_process_frames(&schema.process_frames, std::convert::identity);
    for (index, k) in kernels.iter().enumerate() {
        let p = &k.process;
        let Some(frame) = &schema.process_frames[index] else {
            continue;
        };
        let Some(source) = p.frame.as_ref() else {
            continue;
        };
        // An unshared root has at most one live activation. Its image
        // can hold a local across delays if each declaration immediately
        // overwrites the whole slot, before any read or suspension.
        let private = !source.observe_writes && source.named.is_empty() && source.gates.is_empty();
        let initialized = |pc: usize, id: usize| {
            let Some((slot, _)) = source.locals.get(id) else {
                return false;
            };
            matches!(p.actions.get(pc+1),Some(Action::Assign(target,Expr{op:Op::Const(..),..})) if target==slot)
        };
        if !shared[index]
            && p.kind == celox_design::ProcessKind::Regular
            && p.program.is_none()
            && !p.waits.is_empty()
            && !p.assertion
            && frame.event_probes.is_empty()
            // Return addresses and shadowed locals live in the
            // activation even when the root itself is unshared.
            && frame.call_returns.is_empty()
            && (private || frame.locals.is_empty() && !source.requests.is_empty())
            && source
                .requests
                .iter()
                .all(crate::simulator::native_io::supported)
            && p.actions.iter().enumerate().all(|(pc, a)| match a {
                Action::Local(i) => private && initialized(pc, *i),
                Action::Fork { .. }
                | Action::WaitFork
                | Action::DisableFork
                | Action::Testbench(_)
                | Action::NewEvent(_) => false,
                _ => true,
            })
        {
            // Without a frame the schedule reads its initial event control
            // from the process slots. An initial body that waits later must
            // still enter in source order, after inputs have been applied.
            schema.processes[index].requires_timed_simulation = frame.starts_with_event_wait;
            schema.process_frames[index] = None;
        }
    }
}

// Determine the shadow slots before projecting source variables so
// the same allocation can hold the scheduler and its sampled operands.
pub(super) fn shadow_widths(domain: &Domain) -> Vec<usize> {
    // Validate the complete edge before reserving any of its
    // shadow slots. A counted write has one packed slot per
    // operand, with one value for each iteration.
    let mut widths = Vec::new();
    let mut repeated_bits = 0usize;
    let ok = updates::edge_operands(&domain.body, &mut |e, trips| {
        if !(1..=4096).contains(&e.width) {
            return None;
        }
        let width = e.width.checked_mul(trips.unwrap_or(1))?;
        if trips.is_some() {
            repeated_bits = repeated_bits.checked_add(width)?;
            if repeated_bits > 1024 * 1024 {
                return None;
            }
        }
        widths.push(width);
        Some(())
    });
    if ok.is_none() {
        widths.clear();
    }
    widths
}

impl Source {
    #[cfg(target_arch = "x86_64")]
    pub(super) fn sample_slots(&self) -> impl Iterator<Item = &AbsoluteAddr> {
        self.shadows
            .iter()
            .zip(&self.masks)
            .filter(|(_, masks)| !masks.is_empty())
            .flat_map(|(slots, masks)| slots.iter().chain(masks))
    }

    pub(super) fn reserve(
        design: &mut RuntimeDesign,
        schema: &mut RuntimeSchema<AbsoluteAddr>,
        addresses: &[AbsoluteAddr],
        domains: &[Domain],
        edge_widths: Option<Vec<Vec<usize>>>,
        native_pending: bool,
        #[cfg(target_arch = "x86_64")] drivers: usize,
        options: &SimulatorOptions,
    ) -> Self {
        let mut shadows = Vec::new();
        #[cfg(target_arch = "x86_64")]
        let mut masks = Vec::new();
        let mut wait_flags = HashMap::default();
        if let Some(edge_widths) = edge_widths {
            let slots = celox_design::SchedulerSlots::declare(
                schema.processes.len(),
                domains.len(),
                schema.nba_sites.len(),
                schema.processes.iter().any(|p| !p.const_delays),
                |name, width| {
                    let a = design.allocate_testbench_slot(width, false);
                    design.name_frame_slot(a, format!("$scheduler.{name}"));
                    a
                },
            );
            // A wait can sample a vector, an X/Z plane, and both edge
            // counters. Reserve the largest snapshot needed at each PC.
            let mut widths = vec![celox_design::SCHEDULER_FLAG_WIDTH; slots.baseline.len()];
            let watched: HashMap<_, _> = schema.watches.iter().map(|w| (w.signal, w)).collect();
            for site in &schema.wait_sites {
                // A short snapshot is cheaper to compare directly. Never
                // reserve unbounded work for marking opaque writes.
                if wait_flags.len() < 8
                    && site.terms.len() >= 16
                    && site
                        .terms
                        .iter()
                        .all(|&(_, kind)| kind == celox_design::CounterKind::Changes)
                    && site.gates.iter().all(Option::is_none)
                {
                    wait_flags.entry(site.process).or_insert_with(|| {
                        let flag = design
                            .allocate_testbench_slot(celox_design::SCHEDULER_FLAG_WIDTH, false);
                        schema.comb_writes.insert(flag);
                        flag
                    });
                }
                let terms = site
                    .terms
                    .iter()
                    .enumerate()
                    .map(|(index, &(signal, kind))| {
                        let meta = &design.state_objects[&signal];
                        (
                            meta.width,
                            options.four_state && meta.is_4state,
                            watched
                                .get(&signal)
                                .and_then(|watch| watch.counter(kind))
                                .is_some(),
                            site.gate(index).is_some_and(|gate| gate.counters.is_some()),
                        )
                    })
                    .collect::<Vec<_>>();
                if let Some(wait) =
                    celox_design::schedule::CompiledWaitLayout::with_gate_counters(&terms)
                {
                    widths[site.process] = widths[site.process].max(wait.bits);
                }
            }
            let level_bits = design.state_objects[&slots.levels].width
                + schema.watches.len() * 3 * celox_design::EVENT_COUNTER_WIDTH;
            for (slot, width) in slots
                .baseline
                .iter()
                .copied()
                .zip(widths)
                .chain([(slots.levels, level_bits)])
            {
                design.resize_frame_slot(slot, width);
            }
            schema.scheduler = Some(celox_design::SchedulerSchema {
                slots,
                unit: None,
                fallback: vec![],
                events: vec![],
                clocks: vec![],
                kernel_events: vec![],
                domain_waits: vec![],
                update_points: false,
                value_change_kernels: vec![],
                refreshes_sample_shadows: false,
            });
            // A delay which can be zero needs the ordered scheduler's
            // round budget and inactive-region services. Bind the ABI before
            // the simulator captures its immutable runtime metadata.
            if !schema.nba_sites.is_empty()
                || schema.processes.iter().any(|p| !p.const_delays)
                || schema
                    .runtime_event_sites
                    .iter()
                    .any(|site| site.deferred.is_some())
            {
                crate::scheduler::declare_native_services(schema);
            }
            for (_domain, widths) in domains.iter().zip(edge_widths) {
                let mut slots = Vec::with_capacity(widths.len());
                for width in widths {
                    let slot = if options.four_state {
                        design.allocate_testbench_logic_slot(width)
                    } else {
                        design.allocate_testbench_slot(width, false)
                    };
                    schema.comb_writes.insert(slot);
                    slots.push(slot);
                }
                #[cfg(target_arch = "x86_64")]
                if comb_warmup(drivers) != 0 {
                    let mut words = Vec::new();
                    // Even a single group can skip both native calls while
                    // its sampled inputs and destinations stay unchanged.
                    if !slots.is_empty() {
                        for _ in 0.._domain.body.len().div_ceil(comb_cache::GROUP * 64) {
                            let slot = design.allocate_testbench_slot(64, false);
                            schema.comb_writes.insert(slot);
                            words.push(slot);
                        }
                    }
                    masks.push(words);
                }
                shadows.push(slots);
            }
        }
        let service_slot = design.allocate_testbench_slot(64, false);
        schema.comb_writes.insert(service_slot);
        Self {
            native_pending,
            service_slot,
            wait_flags,
            counters: Default::default(),
            gates: Default::default(),
            slices: Default::default(),
            watches: Default::default(),
            addresses: addresses.to_vec(),
            shadows,
            #[cfg(target_arch = "x86_64")]
            masks,
        }
    }
}

pub(super) fn stable(a: AbsoluteAddr) -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, a)
}

const MAX_EXPR_INSTRUCTIONS: usize = 32768;

// A feedback component is one unit, with no second batch of statements
// after the body. Reserve a load, case comparison and OR per signal,
// plus the zero, the decrement operand and the subtraction.
fn feedback_fits(body: usize, signals: usize) -> bool {
    MAX_EXPR_INSTRUCTIONS.saturating_sub(body) >= signals.saturating_mul(3).saturating_add(3)
}

/// Break and continue are scoped to the innermost loop. A return
/// always reaches the block that restores this call's automatic locals.
struct FunctionFlow {
    exit: celox_sir::BlockId,
    eager: bool,
    loops: Vec<(celox_sir::BlockId, celox_sir::BlockId)>,
    named: Vec<(u64, celox_sir::BlockId)>,
}

// The standalone probe starts at zero, while the actual assignment may
// follow other drivers. Charge exactly what copy_lanes will emit so an
// accepted probe also fits the remaining space, including an exact fit.
fn copy_fits(used: usize, lanes: usize, convert: bool) -> bool {
    let cost = 2 + usize::from(convert);
    lanes <= MAX_EXPR_INSTRUCTIONS.saturating_sub(used) / cost
}

struct Compiler<'a> {
    // Operands of === and !== can carry a temporary mask even when the
    // state image has no mask planes. Never change the storage layout.
    keep_unknown: bool,
    schema: Option<&'a RuntimeSchema<AbsoluteAddr>>,
    functions: &'a HashMap<usize, Function>,
    active: Vec<usize>,
    services: Option<Vec<Service>>,
    flow: services::FlowTargets,
    source: &'a Source,
    layout: &'a MemoryLayout,
    observer: &'a Observer,
    b: SIRBuilder<RegionedAbsoluteAddr>,
}

// Static SIR offsets count logical bits. A physical lane can end
// in padding, so no single access may run into the next element.
// Callers check that the range is inside the object.
fn element_parts(
    start: usize,
    width: usize,
    lane: usize,
) -> impl ExactSizeIterator<Item = (usize, usize)> + DoubleEndedIterator + Clone {
    let end = start + width;
    (start / lane..end.div_ceil(lane)).map(move |i| {
        let base = i * lane;
        let bit = base.max(start);
        (bit, (end - bit).min(lane - (bit - base)))
    })
}

// A feedback group can propagate a change one driver per iteration.
// Keep the original iteration order and convergence test. Each bit
// represents one consecutive batch of drivers that needs to run.
const FEEDBACK_BATCH: usize = 8;

#[derive(Default)]
struct FeedbackBatch {
    calls: bool,
    signals: Vec<usize>,
    readers: u64,
    forward: u64,
}

impl Job {
    fn feedback_batches(
        &self,
        layout: &MemoryLayout,
        body: &[Stmt],
        signals: &[usize],
    ) -> Option<Vec<FeedbackBatch>> {
        if body.len() < 32 || body.len() > 64 * FEEDBACK_BATCH || layout.trace.is_some() {
            return None;
        }
        let mut batches: Vec<FeedbackBatch> = (0..body.len().div_ceil(FEEDBACK_BATCH))
            .map(|_| FeedbackBatch::default())
            .collect();
        let mut readers = HashMap::<usize, u64>::default();
        let mut writers = HashMap::default();
        let mut hidden = Vec::new();
        let mut writes = Vec::new();
        for (position, stmt) in body.iter().enumerate() {
            let chunk = position / FEEDBACK_BATCH;
            let bit = 1u64 << chunk;
            writes.clear();
            // No side effects or implicit writes may be skipped.
            let private = hidden.len();
            comb_cache::feedback_outputs(stmt, &self.functions, &mut writes, &mut hidden)?;
            if hidden.len() != private {
                // Calls overwrite their own hidden storage and can share
                // it with another invocation. Always replay them in order.
                batches[chunk].calls = true;
            }
            for &i in &writes {
                let a = self.source.addresses[i];
                if self.observer.observed(i)
                    || self.source.watches.contains_key(&a)
                    || self.source.slices.contains_key(&a)
                    || writers.insert(i, chunk).is_some_and(|other| other != chunk)
                {
                    return None;
                }
            }
            stmt.visit(&mut |i| *readers.entry(i).or_default() |= bit, &mut |_| {});
        }
        if !comb_cache::hidden_disjoint(body, &hidden) {
            return None;
        }
        for i in hidden {
            let a = self.source.addresses[i];
            if self.observer.observed(i)
                || self.source.watches.contains_key(&a)
                || self.source.slices.contains_key(&a)
            {
                return None;
            }
            readers.entry(i).or_default();
        }
        // Two logical signals may share physical storage. Restrict the
        // partition to disjoint objects, including their unknown planes.
        let mut ranges = Vec::with_capacity(readers.len() + writers.len());
        for &i in readers
            .keys()
            .chain(writers.keys().filter(|i| !readers.contains_key(*i)))
        {
            let a = self.source.addresses[i];
            let start = layout.offsets[&a];
            let planes = 1 + usize::from(layout.four_state && layout.is_4states[&a]);
            ranges.push((start, start + layout.plane_size(&a) * planes));
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|p| p[0].1 > p[1].0) {
            return None;
        }
        for &i in signals {
            let owner = writers.remove(&i)?;
            let batch = &mut batches[owner];
            batch.signals.push(i);
            batch.readers |= readers.get(&i).copied().unwrap_or(0);
        }
        // A purely forward output is outside the convergence test.
        // Schedule its downstream consumers unconditionally in this
        // pass, without requesting an additional iteration.
        for (i, owner) in writers {
            let consumers = readers.get(&i).copied().unwrap_or(0);
            let earlier = (1u64 << owner) - 1;
            if consumers & earlier != 0 {
                return None;
            }
            batches[owner].forward |= consumers & !(1u64 << owner);
        }
        Some(batches)
    }
}

impl Compiler<'_> {
    fn reg(&mut self, w: usize, logic: bool) -> RegisterId {
        if logic && self.keep_unknown {
            self.b.alloc_logic(w)
        } else {
            self.b.alloc_bit(w, false)
        }
    }

    // A procedural branch is taken only for a known one. Branch tests
    // the payload, so clear X/Z bits even when the guard was sampled.
    fn branch_bits(&mut self, value: RegisterId) -> RegisterId {
        let ty = self.b.register(&value);
        if !matches!(ty, celox_sir::RegisterType::Logic { .. }) {
            return value;
        }
        let bits = self.b.alloc_bit(ty.width(), false);
        self.b.emit(I::Unary(bits, UnaryOp::ToTwoState, value));
        bits
    }

    fn load(&mut self, a: AbsoluteAddr) -> Option<RegisterId> {
        let w = self.layout.widths[&a];
        if w > 4096 || w == 0 {
            return None;
        }
        let r = self.reg(w, self.layout.is_4states[&a]);
        let inst = self.load_part(a, 0, w, r)?;
        self.b.emit(inst);
        Some(r)
    }

    fn load_part(
        &mut self,
        a: AbsoluteAddr,
        start: usize,
        w: usize,
        r: RegisterId,
    ) -> Option<I<RegionedAbsoluteAddr>> {
        if let Some(array) = self.layout.unpacked_arrays.get(&a) {
            let lane = array.element_width;
            if lane == 0 {
                return None;
            }
            let parts = element_parts(start, w, lane);
            if parts.len() > 1 {
                if parts.len() + 1
                    > MAX_EXPR_INSTRUCTIONS.saturating_sub(self.b.built().instructions)
                {
                    return None;
                }
                let mut regs = Vec::with_capacity(parts.len());
                for (at, width) in parts.rev() {
                    let part = self.reg(width, self.layout.is_4states[&a]);
                    self.b.emit(I::Load(part, stable(a), Static(at), width));
                    regs.push(part);
                }
                return Some(I::Concat(r, regs));
            }
        }
        Some(I::Load(r, stable(a), Static(start), w))
    }

    fn store(&mut self, a: AbsoluteAddr, r: RegisterId) -> Option<()> {
        self.store_part(a, Static(0), self.layout.widths[&a], r)
    }

    fn store_part(
        &mut self,
        a: AbsoluteAddr,
        offset: celox_sir::SIROffset,
        w: usize,
        r: RegisterId,
    ) -> Option<()> {
        if self.b.register(&r).width() != w {
            return None;
        }
        let r = if !(self.layout.four_state && self.layout.is_4states[&a])
            && matches!(self.b.register(&r), celox_sir::RegisterType::Logic { .. })
        {
            let bits = self.b.alloc_bit(w, false);
            self.b.emit(I::Unary(bits, UnaryOp::ToTwoState, r));
            bits
        } else {
            r
        };
        let ranges = self.source.slices.get(&a);
        if let Some(array) = self.layout.unpacked_arrays.get(&a) {
            if ranges.is_some() {
                return None;
            }
            match offset {
                Static(bit) if array.element_width > 0 => {
                    let parts = element_parts(bit, w, array.element_width);
                    if parts.len() > 1 {
                        // A watched write must report exactly one change.
                        if self.source.watches.contains_key(&a)
                            || !copy_fits(self.b.built().instructions, parts.len(), false)
                        {
                            return None;
                        }
                        let logic =
                            matches!(self.b.register(&r), celox_sir::RegisterType::Logic { .. });
                        for (at, width) in parts {
                            let piece = self.reg(width, logic);
                            self.b.emit(I::Slice(piece, r, at - bit, width));
                            self.b.emit(I::Store(
                                stable(a),
                                Static(at),
                                width,
                                piece,
                                vec![],
                                vec![],
                            ));
                        }
                        return Some(());
                    }
                }
                celox_sir::SIROffset::Element { .. } => {}
                _ => return None,
            }
        }
        let mut old = Vec::new();
        if let Some(ranges) = ranges {
            for range in ranges {
                if !(1..=4096).contains(&range.width)
                    || range.lsb.checked_add(range.width)? > self.layout.widths[&a]
                {
                    return None;
                }
                let value = self.reg(range.width, self.layout.is_4states[&a]);
                self.b
                    .emit(I::Load(value, stable(a), Static(range.lsb), range.width));
                old.push(value);
            }
        }
        let write = I::Store(stable(a), offset, w, r, vec![], vec![]);
        if let Some(watch) = self.source.watches.get(&a) {
            let ty = self.b.register(&r).clone();
            celox_frontend_core::watch::emit_watched(&mut self.b, watch, write, Some(&ty));
        } else {
            self.b.emit(write);
        }
        // Count a pulse even if a later store restores the original bits
        // before the next settle. Case inequality distinguishes X and Z.
        if let Some(ranges) = ranges {
            for (range, before) in ranges.iter().zip(old) {
                let after = self.reg(range.width, self.layout.is_4states[&a]);
                self.b
                    .emit(I::Load(after, stable(a), Static(range.lsb), range.width));
                let changed = self.reg(1, false);
                self.b
                    .emit(I::Binary(changed, before, BinaryOp::NeCase, after));
                let counter = self.load(range.counter)?;
                let width = celox_design::EVENT_COUNTER_WIDTH;
                let next = self.reg(width, false);
                self.b
                    .emit(I::Binary(next, counter, BinaryOp::Add, changed));
                self.b.emit(I::Store(
                    stable(range.counter),
                    Static(0),
                    width,
                    next,
                    vec![],
                    vec![],
                ));
            }
        }
        Some(())
    }

    fn put(&mut self, a: AbsoluteAddr, n: u64) -> Option<()> {
        let r = self.b.alloc_bit(self.layout.widths[&a], false);
        self.b.emit(I::Imm(r, SIRValue::new(n)));
        self.store(a, r)
    }

    // Only automatic, side-effect-free calls can be speculated by muxes.
    // Save the caller after evaluating every actual, including nested calls
    // of the same function. A return jumps to the shared restoration block.
    fn invoke(&mut self, call: &Invocation, eager: bool) -> Option<RegisterId> {
        let f = self.functions.get(&call.function)?;
        if !call.outputs.is_empty()
            || !call.references.is_empty()
            || self.active.contains(&call.function)
            || self.active.len() >= 64
        {
            return None;
        }
        // An unconditional call may leave the static arguments and return
        // slot in place. Only automatic locals are saved and restored.
        let writable = |i| {
            f.locals.contains(&i) || eager && (call.parameters.contains(&i) || Some(i) == f.result)
        };
        let mut private = call.parameters.iter().copied().all(writable);
        for step in &f.body {
            step.accesses(&mut |_| {}, &mut |i| private &= writable(i));
        }
        if !private {
            return None;
        }
        let args = call
            .arguments
            .iter()
            .map(|a| self.expr(a))
            .collect::<Option<Vec<_>>>()?;
        let mut saved = Vec::new();
        for &i in &f.locals {
            let a = self.dest(i)?;
            saved.push((a, self.load(a)?));
        }
        for (&i, arg) in call.parameters.iter().zip(args) {
            self.store(self.dest(i)?, arg)?;
        }
        self.active.push(call.function);
        let stream = self.flow.stream;
        if !eager {
            self.flow.stream = None;
        }
        let exit = self.b.new_block();
        self.function_steps(
            &f.body,
            exit,
            &mut FunctionFlow {
                exit,
                eager,
                loops: Vec::new(),
                named: Vec::new(),
            },
        )?;
        self.b.switch_to_block(exit);
        self.flow.stream = stream;
        let value = self.load(self.source.addresses[f.result?])?;
        for (a, r) in saved {
            self.store(a, r)?;
        }
        self.active.pop();
        Some(value)
    }

    fn function_steps(
        &mut self,
        body: &[FunctionStep],
        next: celox_sir::BlockId,
        flow: &mut FunctionFlow,
    ) -> Option<()> {
        for (i, step) in body.iter().enumerate() {
            match step {
                FunctionStep::Return => {
                    self.b.seal_block(Term::Jump(flow.exit, vec![]));
                    return Some(());
                }
                FunctionStep::Continue | FunctionStep::Break => {
                    let &(end, advance) = flow.loops.last()?;
                    let target = if matches!(step, FunctionStep::Continue) {
                        advance
                    } else {
                        end
                    };
                    self.b.seal_block(Term::Jump(target, vec![]));
                    return Some(());
                }
                FunctionStep::Named(id, body) => {
                    let end = self.b.new_block();
                    flow.named.push((*id, end));
                    self.function_steps(body, end, flow)?;
                    flow.named.pop();
                    self.b.switch_to_block(end);
                }
                FunctionStep::Disable(id) => {
                    let &(_, end) = flow.named.iter().rev().find(|(name, _)| name == id)?;
                    self.b.seal_block(Term::Jump(end, vec![]));
                    return Some(());
                }
                FunctionStep::Loop(test, body, step) => {
                    // A loop on a speculative path may not terminate even
                    // if all of its stores are local.
                    if !flow.eager {
                        return None;
                    }
                    self.function_loop(test, body, step, flow)?;
                }
                FunctionStep::Execute(stmt) => self.statement(stmt)?,
                FunctionStep::Case(selector, arms, default) => {
                    let selected = self.expr(selector)?;
                    let end = self.b.new_block();
                    for (labels, branch) in arms {
                        let matched = self.b.new_block();
                        for label in labels {
                            if label.width != selector.width {
                                return None;
                            }
                            let value = self.expr(label)?;
                            let hit = self.reg(1, false);
                            self.b
                                .emit(I::Binary(hit, selected, BinaryOp::EqCase, value));
                            let other = self.b.new_block();
                            self.b.seal_block(Term::Branch {
                                cond: hit,
                                true_block: (matched, vec![]),
                                false_block: (other, vec![]),
                            });
                            self.b.switch_to_block(other);
                        }
                        let miss = self.b.new_block();
                        self.b.seal_block(Term::Jump(miss, vec![]));
                        self.b.switch_to_block(matched);
                        self.function_steps(branch, end, flow)?;
                        self.b.switch_to_block(miss);
                    }
                    self.function_steps(default, end, flow)?;
                    self.b.switch_to_block(end);
                }
                FunctionStep::If(test, yes, no) => {
                    let cond = self.expr(test)?;
                    let cond = self.branch_bits(cond);
                    let left = self.b.new_block();
                    let right = self.b.new_block();
                    let end = if i + 1 == body.len() {
                        next
                    } else {
                        self.b.new_block()
                    };
                    self.b.seal_block(Term::Branch {
                        cond,
                        true_block: (left, vec![]),
                        false_block: (right, vec![]),
                    });
                    for (block, arm) in [(left, yes), (right, no)] {
                        self.b.switch_to_block(block);
                        self.function_steps(arm, end, flow)?;
                    }
                    if end == next {
                        return Some(());
                    }
                    self.b.switch_to_block(end);
                }
            }
        }
        self.b.seal_block(Term::Jump(next, vec![]));
        Some(())
    }

    fn function_loop(
        &mut self,
        test: &LoopTest,
        body: &[FunctionStep],
        step: &[FunctionStep],
        flow: &mut FunctionFlow,
    ) -> Option<()> {
        let enter = self.b.new_block();
        let advance = self.b.new_block();
        let tail = self.b.new_block();
        let end = self.b.new_block();
        let branch = |this: &mut Self, test: &Expr| -> Option<()> {
            let raw = this.expr(test)?;
            let cond = this.branch_bits(raw);
            this.b.seal_block(Term::Branch {
                cond,
                true_block: (enter, vec![]),
                false_block: (end, vec![]),
            });
            Some(())
        };
        let mut back = Term::Jump(enter, vec![]);
        match test {
            LoopTest::Before(test) => {
                let head = self.b.new_block();
                self.b.seal_block(Term::Jump(head, vec![]));
                self.b.switch_to_block(head);
                branch(self, test)?;
                back = Term::Jump(head, vec![]);
            }
            LoopTest::Repeat(expr) => {
                // Sample once, including X/Z and signed nonpositive counts.
                let width = expr.width;
                let raw = self.expr(expr)?;
                let zero = self.reg(width, false);
                self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
                let positive = self.reg(1, true);
                let gt = if expr.signed {
                    BinaryOp::GtS
                } else {
                    BinaryOp::GtU
                };
                self.b.emit(I::Binary(positive, raw, gt, zero));
                let cond = self.branch_bits(positive);
                let bits = self.branch_bits(raw);
                // Eval::run_loop clamps positive counts to usize::MAX.
                // Preserve high bits when checking sign, X/Z and overflow.
                let bits = if width > usize::BITS as usize {
                    let max = self.reg(width, false);
                    self.b.emit(I::Imm(max, SIRValue::new(usize::MAX as u64)));
                    let above = self.reg(1, false);
                    self.b.emit(I::Binary(above, bits, BinaryOp::GtU, max));
                    let bounded = self.reg(width, false);
                    self.b.emit(I::Mux(bounded, above, max, bits));
                    bounded
                } else {
                    bits
                };
                let initial = self.reg(width, false);
                self.b.emit(I::Mux(initial, cond, bits, zero));
                let count = self.reg(width, false);
                let head = self.b.new_block_with(vec![count]);
                self.b.seal_block(Term::Jump(head, vec![initial]));
                self.b.switch_to_block(head);
                let more = self.reg(1, false);
                self.b.emit(I::Binary(more, count, BinaryOp::NeCase, zero));
                let one = self.reg(width, false);
                self.b.emit(I::Imm(one, SIRValue::new(1u8)));
                let rest = self.reg(width, false);
                self.b.emit(I::Binary(rest, count, BinaryOp::Sub, one));
                self.b.seal_block(Term::Branch {
                    cond: more,
                    true_block: (enter, vec![]),
                    false_block: (end, vec![]),
                });
                back = Term::Jump(head, vec![rest]);
            }
            LoopTest::After(_) | LoopTest::Always => {
                self.b.seal_block(Term::Jump(enter, vec![]));
            }
        }
        self.b.switch_to_block(enter);
        flow.loops.push((end, advance));
        self.function_steps(body, advance, flow)?;
        flow.loops.pop();
        self.b.switch_to_block(advance);
        flow.loops.push((end, tail));
        self.function_steps(step, tail, flow)?;
        flow.loops.pop();
        self.b.switch_to_block(tail);
        if let LoopTest::After(test) = test {
            branch(self, test)?;
        } else {
            self.b.seal_block(back);
        }
        self.b.switch_to_block(end);
        Some(())
    }

    // Match Eval::draw. The low word is the previous draw. The marker
    // above it distinguishes a zero draw from a stream never touched.
    fn draw(&mut self) -> Option<RegisterId> {
        use celox_frontend_core::direct::{URANDOM_INCREMENT, URANDOM_MULTIPLIER};
        let (state, initial) = self.flow.stream?;
        let saved = self.load(state)?;
        let width = self.layout.widths[&state];
        if width <= 32 || self.layout.is_4states[&state] {
            return None;
        }
        let mut imm = |n: u32, width: usize| {
            let r = self.b.alloc_bit(width, false);
            self.b.emit(I::Imm(r, SIRValue::new(n)));
            r
        };
        let zero = imm(0, width);
        let begin = imm(initial, 32);
        let mult = imm(URANDOM_MULTIPLIER, 32);
        let inc = imm(URANDOM_INCREMENT, 32);
        let touched = imm(1, width - 32);
        let first = self.b.alloc_bit(1, false);
        let low = self.b.alloc_bit(32, false);
        let seed = self.b.alloc_bit(32, false);
        let product = self.b.alloc_bit(32, false);
        let draw = self.b.alloc_bit(32, false);
        let updated = self.b.alloc_bit(width, false);
        self.b.emit(I::Binary(first, saved, BinaryOp::Eq, zero));
        self.b.emit(I::Slice(low, saved, 0, 32));
        self.b.emit(I::Mux(seed, first, begin, low));
        self.b.emit(I::Binary(product, seed, BinaryOp::Mul, mult));
        self.b.emit(I::Binary(draw, product, BinaryOp::Add, inc));
        self.b.emit(I::Concat(updated, vec![touched, draw]));
        self.store(state, updated)?;
        Some(draw)
    }

    // A streaming concatenation evaluates each argument once, in source
    // order. The layout lists its fields from most to least significant,
    // including any padding and conversions to two-state storage.
    fn gather(
        &mut self,
        parts: &[celox_frontend_core::direct::StreamPart],
        args: &[Expr],
        eager: bool,
    ) -> Option<Vec<RegisterId>> {
        let inputs = args
            .iter()
            .map(|arg| self.value(arg, eager))
            .collect::<Option<Vec<_>>>()?;
        let mut fields = Vec::with_capacity(parts.len());
        for part in parts {
            let width = part.width;
            if width == 0 {
                continue;
            }
            if self.b.built().instructions + 3 > MAX_EXPR_INSTRUCTIONS {
                return None;
            }
            let field = if let Some((index, shift)) = part.source {
                let input = *inputs.get(index)?;
                let total = self.b.register(&input).width();
                if shift.checked_add(width)? > total {
                    return None;
                }
                let lane = if width == total {
                    input
                } else {
                    let lane = self.reg(width, true);
                    self.b.emit(I::Slice(lane, input, shift, width));
                    lane
                };
                if part.two_state {
                    self.branch_bits(lane)
                } else {
                    lane
                }
            } else {
                let pad = self.reg(width, !part.two_state);
                let missing = if part.two_state {
                    BigUint::zero()
                } else if self.layout.four_state {
                    low_mask(width)
                } else {
                    // A temporary X can still affect an enclosing expression.
                    return None;
                };
                self.b.emit(I::Imm(
                    pad,
                    SIRValue::new_four_state(missing.clone(), missing),
                ));
                pad
            };
            fields.push(field);
        }
        Some(fields)
    }

    // Net resolution packs {mask, data} at the declared bit width.
    // The native plane instructions move complete 64-bit words. Put
    // padding above each plane, never between their logical lanes.
    fn pack_planes(&mut self, src: RegisterId, width: usize) -> RegisterId {
        let aligned = width.next_multiple_of(64);
        let value = if width == aligned {
            src
        } else {
            let zero = self.reg(aligned - width, false);
            self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
            let padded = self.reg(aligned, true);
            self.b.emit(I::Concat(padded, vec![zero, src]));
            padded
        };
        let planes = self.reg(2 * aligned, false);
        self.b.emit(I::Unary(planes, UnaryOp::ToPlanes, value));
        if width == aligned {
            return planes;
        }
        let [mask, bits] = [aligned, 0].map(|start| {
            let part = self.reg(width, false);
            self.b.emit(I::Slice(part, planes, start, width));
            part
        });
        let packed = self.reg(2 * width, false);
        self.b.emit(I::Concat(packed, vec![mask, bits]));
        packed
    }

    fn unpack_planes(&mut self, src: RegisterId, width: usize) -> RegisterId {
        let aligned = width.next_multiple_of(64);
        let planes = self.reg(2 * aligned, false);
        if width == aligned {
            self.b.emit(I::Slice(planes, src, 0, 2 * width));
        } else {
            let [mask, bits] = [width, 0].map(|start| {
                let part = self.reg(width, false);
                self.b.emit(I::Slice(part, src, start, width));
                part
            });
            let zero = self.reg(aligned - width, false);
            self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
            self.b.emit(I::Concat(planes, vec![zero, mask, zero, bits]));
        }
        let value = self.reg(aligned, true);
        self.b.emit(I::Unary(value, UnaryOp::FromPlanes, planes));
        if width == aligned {
            return value;
        }
        let result = self.reg(width, true);
        self.b.emit(I::Slice(result, value, 0, width));
        result
    }

    // Keep the JIT unit bounded even for a wide exponent. The loop shifts
    // out one bit per trip and multiplies at the result width, so no
    // intermediate can grow with the numeric value of the exponent.
    fn power(&mut self, base: &Expr, exp: &Expr, eager: bool) -> Option<RegisterId> {
        let w = base.width;
        let n = exp.width;
        if n == 0 || n > 4096 {
            return None;
        }
        if let (Op::Const(a, m), Op::Const(b, q)) = (&base.op, &exp.op)
            && m.is_zero()
            && q.is_zero()
            && !(exp.signed && b.bit(n as u64 - 1))
        {
            let r = self.reg(w, false);
            let value = a.modpow(b, &(BigUint::from(1u8) << w));
            self.b.emit(I::Imm(r, SIRValue::new(value)));
            return Some(r);
        }
        let left = self.value(base, eager)?;
        let right = self.value(exp, eager)?;
        let a = self.branch_bits(left);
        let b = self.branch_bits(right);
        let zero = self.reg(w, false);
        let one = self.reg(w, false);
        let empty = self.reg(n, false);
        self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
        self.b.emit(I::Imm(one, SIRValue::new(1u8)));
        self.b.emit(I::Imm(empty, SIRValue::new(0u8)));
        let unknown = if self.keep_unknown {
            let x = self.reg(w, true);
            let mask = low_mask(w);
            self.b
                .emit(I::Imm(x, SIRValue::new_four_state(mask.clone(), mask)));
            x
        } else {
            zero
        };
        let mut initial = b;
        let mut start = one;
        if exp.signed {
            // Negative powers truncate to zero except for 0 and ±1.
            let negative = self.reg(1, false);
            self.b.emit(I::Slice(negative, b, n - 1, 1));
            let nonnegative = self.reg(n, false);
            self.b.emit(I::Mux(nonnegative, negative, empty, b));
            initial = nonnegative;
            let mut value = zero;
            if base.signed {
                let all = self.reg(w, false);
                self.b.emit(I::Imm(all, SIRValue::new(low_mask(w))));
                let odd = self.reg(1, false);
                self.b.emit(I::Slice(odd, b, 0, 1));
                let parity = self.reg(w, false);
                self.b.emit(I::Mux(parity, odd, all, one));
                let negative_one = self.reg(1, false);
                self.b.emit(I::Binary(negative_one, a, BinaryOp::Eq, all));
                value = self.reg(w, false);
                self.b.emit(I::Mux(value, negative_one, parity, zero));
            }
            // A known zero base with a negative exponent follows the
            // arithmetic mode, even in an operand retaining temporary Xs.
            let zero_power = if self.layout.four_state {
                unknown
            } else {
                zero
            };
            for (base, result) in [(one, one), (zero, zero_power)] {
                let test = self.reg(1, false);
                let select = self.reg(w, true);
                self.b.emit(I::Binary(test, a, BinaryOp::Eq, base));
                self.b.emit(I::Mux(select, test, result, value));
                value = select;
            }
            start = self.reg(w, true);
            self.b.emit(I::Mux(start, negative, value, one));
        }
        let acc = self.reg(w, exp.signed);
        let factor = self.reg(w, false);
        let count = self.reg(n, false);
        let head = self.b.new_block_with(vec![acc, factor, count]);
        let body = self.b.new_block();
        let end = self.b.new_block();
        self.b.seal_block(Term::Jump(head, vec![start, a, initial]));
        self.b.switch_to_block(head);
        let more = self.reg(1, false);
        self.b.emit(I::Binary(more, count, BinaryOp::NeCase, empty));
        self.b.seal_block(Term::Branch {
            cond: more,
            true_block: (body, vec![]),
            false_block: (end, vec![]),
        });
        self.b.switch_to_block(body);
        let bit = self.reg(1, false);
        let product = self.reg(w, exp.signed);
        let next = self.reg(w, exp.signed);
        let square = self.reg(w, false);
        let rest = self.reg(n, false);
        let shift = self.reg(1, false);
        self.b.emit(I::Slice(bit, count, 0, 1));
        self.b.emit(I::Binary(product, acc, BinaryOp::Mul, factor));
        self.b.emit(I::Mux(next, bit, product, acc));
        self.b
            .emit(I::Binary(square, factor, BinaryOp::Mul, factor));
        self.b.emit(I::Imm(shift, SIRValue::new(1u8)));
        self.b.emit(I::Binary(rest, count, BinaryOp::Shr, shift));
        self.b
            .seal_block(Term::Jump(head, vec![next, square, rest]));
        self.b.switch_to_block(end);
        if left == a && right == b {
            return Some(acc);
        }
        // Even X**0 and 1**Z are all X. Check both complete operands.
        let first = self.reg(1, false);
        let second = self.reg(1, false);
        let known = self.reg(1, false);
        let result = self.reg(w, true);
        self.b.emit(I::Binary(first, left, BinaryOp::EqCase, a));
        self.b.emit(I::Binary(second, right, BinaryOp::EqCase, b));
        self.b.emit(I::Binary(known, first, BinaryOp::And, second));
        self.b.emit(I::Mux(result, known, acc, unknown));
        Some(result)
    }

    // The clock stores ticks at global precision. Round at the scope
    // of the call, then apply the 32-bit truncation of $stime. Splitting
    // off the remainder avoids overflowing ticks near u64::MAX.
    fn time_value(&mut self, unit: u64, width: usize) -> Option<RegisterId> {
        let addr = *self.schema?.time_slots.first()?;
        if unit == 0 || self.layout.widths[&addr] != 64 {
            return None;
        }
        let ticks = self.load(addr)?;
        let rounded = if unit == 1 {
            ticks
        } else {
            let divisor = self.reg(64, false);
            let half = self.reg(64, false);
            let whole = self.reg(64, false);
            let remainder = self.reg(64, false);
            let up = self.reg(1, false);
            let increment = self.reg(64, false);
            let result = self.reg(64, false);
            self.b.emit(I::Imm(divisor, SIRValue::new(unit)));
            self.b.emit(I::Imm(half, SIRValue::new(unit.div_ceil(2))));
            self.b
                .emit(I::Binary(whole, ticks, BinaryOp::DivU, divisor));
            self.b
                .emit(I::Binary(remainder, ticks, BinaryOp::RemU, divisor));
            self.b.emit(I::Binary(up, remainder, BinaryOp::GeU, half));
            self.b.emit(I::Unary(increment, UnaryOp::Ident, up));
            self.b
                .emit(I::Binary(result, whole, BinaryOp::Add, increment));
            result
        };
        match width {
            64 => Some(rounded),
            32 => {
                let r = self.reg(32, false);
                self.b.emit(I::Slice(r, rounded, 0, 32));
                Some(r)
            }
            _ => None,
        }
    }

    fn expr(&mut self, e: &Expr) -> Option<RegisterId> {
        self.value(e, false)
    }

    // Eager operands execute exactly once in source order. Do not pass
    // this permission through a mux, a short circuit, or a function body
    // that may itself be speculative.
    fn value(&mut self, e: &Expr, eager: bool) -> Option<RegisterId> {
        let w = e.width;
        if w == 0 || w > 4096 || self.b.built().instructions > MAX_EXPR_INSTRUCTIONS {
            return None;
        }
        if eager
            && w == celox_design::HANDLE_WIDTH
            && let Op::String(bytes) = &e.op
        {
            return self.string_literal(bytes);
        }
        if let Op::Container(
            celox_frontend_core::direct::ContainerMethod::Call(celox_heap::containers::EXISTS),
            layout,
            args,
        ) = &e.op
        {
            return self.exists(*layout, args, w);
        }
        if let Op::Container(
            celox_frontend_core::direct::ContainerMethod::Element { .. },
            layout,
            args,
        ) = &e.op
        {
            return self.element(*layout, args, w);
        }
        if eager
            && w == 32
            && let Op::Object(method, args) = &e.op
            && matches!(
                **method,
                celox_frontend_core::direct::ObjectMethod::Random { range: false }
            )
            && args.is_empty()
        {
            return self.draw();
        }
        if let Op::Invoke(call) = &e.op {
            let result = self.invoke(call, eager)?;
            return (self.b.register(&result).width() == w).then_some(result);
        }
        if let Op::Power(base, exp) = &e.op
            && base.width == w
        {
            return self.power(base, exp, eager);
        }
        if let Op::Time(unit) = e.op {
            return self.time_value(unit, w);
        }
        if let Op::Read(i) = e.op {
            let a = self.source.addresses[i];
            if self.layout.widths[&a] != w {
                return None;
            }
            return self.load(a);
        }
        if let Op::Unary(UnaryOp::Ident, a) = &e.op
            && w == a.width
        {
            return self.value(a, eager);
        }
        if let Op::Unary(op @ (UnaryOp::ToPlanes | UnaryOp::FromPlanes), a) = &e.op {
            let value = self.value(a, eager)?;
            return match op {
                UnaryOp::ToPlanes if w == 2 * a.width => Some(self.pack_planes(value, a.width)),
                UnaryOp::FromPlanes if a.width == 2 * w => Some(self.unpack_planes(value, w)),
                _ => None,
            };
        }
        if let Op::Unary(UnaryOp::Ident, wide) = &e.op
            && wide.width > 4096
            && w <= 64
        {
            return self.narrow_shift(wide, w);
        }
        let r = self.reg(w, !matches!(e.op, Op::Unary(UnaryOp::ToTwoState, _)));
        let inst = match &e.op {
            Op::Const(v, m) if self.keep_unknown || m.bits() == 0 => {
                I::Imm(r, SIRValue::new_four_state(v.clone(), m.clone()))
            }
            Op::Unary(UnaryOp::ToTwoState, a) if let Op::Const(v, m) = &a.op => {
                I::Imm(r, SIRValue::new(v & (low_mask(w) ^ (m & low_mask(w)))))
            }
            Op::Unary(UnaryOp::Ident, a) if w < a.width => I::Slice(r, self.value(a, eager)?, 0, w),
            Op::Unary(UnaryOp::Ident, a) => {
                let lo = self.value(a, eager)?;
                let n = w - a.width;
                if e.signed {
                    let sign = self.reg(1, true);
                    self.b.emit(I::Slice(sign, lo, a.width.checked_sub(1)?, 1));
                    let mut parts = vec![sign; n];
                    parts.push(lo);
                    I::Concat(r, parts)
                } else {
                    let hi = self.b.alloc_bit(n, false);
                    self.b.emit(I::Imm(hi, SIRValue::new(0u8)));
                    I::Concat(r, vec![hi, lo])
                }
            }
            // The native float instruction operates on a single word.
            // Link the wide conversion through the direct runtime service.
            Op::Unary(UnaryOp::Float { .. }, a) if a.width > 64 || w > 64 => return None,
            Op::Unary(op, a) if !a.signed || w <= a.width => I::Unary(r, *op, self.expr(a)?),
            Op::ElementOffset(a, ..) | Op::Window(a, ..) | Op::Index(None, a) if w == a.width => {
                return self.expr(a);
            }
            Op::Index(Some(_), _) => return None,
            Op::Slice(a, index)
                if let Op::Read(i) = a.op
                    && (self
                        .layout
                        .unpacked_arrays
                        .contains_key(&self.source.addresses[i])
                        || self.packed_window(i, a.width, index, w)) =>
            {
                return self.memory_slice(i, index, w);
            }
            Op::Slice(a, index) => {
                // Pad both ends so a partial selection retains all in-range
                // lanes. Saturate the shift before adding the low padding.
                let n = a.width.checked_add(w.checked_mul(2)?)?;
                if n > 4096 {
                    return None;
                }
                let bits = index
                    .width
                    .max(usize::BITS as usize - n.leading_zeros() as usize + 1);
                let raw = self.expr(index)?;
                let pos = self.extend_index(index, raw, bits);
                let shift = self.reg(bits, true);
                let offset = self.reg(bits, false);
                self.b.emit(I::Imm(offset, SIRValue::new(w as u64)));
                self.b.emit(I::Binary(shift, pos, BinaryOp::Add, offset));
                let limit = self.reg(bits, false);
                self.b
                    .emit(I::Imm(limit, SIRValue::new((a.width + w) as u64)));
                let fits = self.reg(1, true);
                self.b.emit(I::Binary(fits, shift, BinaryOp::LtU, limit));
                let valid = self.reg(1, false);
                self.b.emit(I::Unary(valid, UnaryOp::ToTwoState, fits));
                let pad = self.reg(w, true);
                let missing = if self.keep_unknown {
                    low_mask(w)
                } else {
                    BigUint::zero()
                };
                self.b.emit(I::Imm(
                    pad,
                    SIRValue::new_four_state(missing.clone(), missing),
                ));
                let value = self.expr(a)?;
                let padded = self.reg(n, true);
                self.b.emit(I::Concat(padded, vec![pad, value, pad]));
                let moved = self.reg(n, true);
                self.b.emit(I::Binary(moved, padded, BinaryOp::Shr, shift));
                let part = self.reg(w, true);
                self.b.emit(I::Slice(part, moved, 0, w));
                let mut selected = part;
                if !index.signed && index.width == bits {
                    let overflow = self.reg(1, true);
                    self.b.emit(I::Binary(overflow, shift, BinaryOp::LtU, pos));
                    selected = self.reg(w, true);
                    self.b.emit(I::Mux(selected, overflow, pad, part));
                }
                I::Mux(r, valid, selected, pad)
            }
            // Wildcards are masks on the RHS, even in a two-state simulation.
            Op::Binary(op @ (BinaryOp::EqWildcard | BinaryOp::NeWildcard), a, b)
                if !self.layout.four_state
                    && a.width == b.width
                    && w == 1
                    && let Op::Const(value, mask) = &b.op =>
            {
                let keep = low_mask(a.width) ^ (mask & low_mask(a.width));
                let lhs = self.expr(a)?;
                let bits = self.reg(a.width, false);
                let masked = self.reg(a.width, false);
                let pattern = self.reg(a.width, false);
                self.b.emit(I::Imm(bits, SIRValue::new(keep.clone())));
                self.b.emit(I::Binary(masked, lhs, BinaryOp::And, bits));
                self.b.emit(I::Imm(pattern, SIRValue::new(value & keep)));
                I::Binary(
                    r,
                    masked,
                    if *op == BinaryOp::EqWildcard {
                        BinaryOp::Eq
                    } else {
                        BinaryOp::Ne
                    },
                    pattern,
                )
            }
            Op::Binary(op, a, b) if !a.signed || w <= a.width => {
                let both = eager && !matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr);
                let outer = self.keep_unknown;
                self.keep_unknown |= matches!(op, BinaryOp::EqCase | BinaryOp::NeCase);
                let operands = self
                    .value(a, both)
                    .and_then(|left| self.value(b, both).map(|right| (left, right)));
                self.keep_unknown = outer;
                let (lhs, rhs) = operands?;
                I::Binary(r, lhs, *op, rhs)
            }
            Op::Mux(c, a, b) if a.width == w && b.width == w => {
                let cond = self.expr(c)?;
                let yes = self.expr(a)?;
                let no = self.expr(b)?;
                if self.keep_unknown {
                    // Preserve Z on a known selection. For an ambiguous
                    // condition normalize shared Z bits to X as in Eval.
                    let selected = self.reg(w, true);
                    let truth = self.reg(1, true);
                    let bits = self.reg(1, false);
                    let known = self.reg(1, false);
                    let zero = self.reg(w, false);
                    let merged = self.reg(w, true);
                    self.b.emit(I::Mux(selected, cond, yes, no));
                    self.b.emit(I::Unary(truth, UnaryOp::Or, cond));
                    self.b.emit(I::Unary(bits, UnaryOp::ToTwoState, truth));
                    self.b.emit(I::Binary(known, truth, BinaryOp::EqCase, bits));
                    self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
                    self.b
                        .emit(I::Binary(merged, selected, BinaryOp::Xor, zero));
                    I::Mux(r, known, selected, merged)
                } else {
                    I::Mux(r, cond, yes, no)
                }
            }
            Op::Select(a, lsb) if lsb.checked_add(w)? <= a.width => {
                if let Op::Read(i) = a.op
                    && let addr = self.source.addresses[i]
                    && self.layout.widths[&addr] == a.width
                    && (a.width > 4096 || self.layout.unpacked_arrays.contains_key(&addr))
                {
                    self.load_part(addr, *lsb, w, r)?
                } else {
                    I::Slice(r, self.expr(a)?, *lsb, w)
                }
            }
            Op::Gather(parts, args) => I::Concat(r, self.gather(parts, args, eager)?),
            Op::Concat(args) if args.iter().map(|a| a.width).sum::<usize>() == w => {
                I::Concat(r, args.iter().map(|a| self.expr(a)).collect::<Option<_>>()?)
            }
            _ => return None,
        };
        self.b.emit(inst);
        Some(r)
    }

    fn dest(&self, i: usize) -> Option<AbsoluteAddr> {
        let address = self.source.addresses[i];
        (!self.observer.gated(i)
            && (!self.observer.observed(i)
                || self.layout.widths[&address] <= 4096
                    && !self.layout.unpacked_arrays.contains_key(&address)))
        .then_some(address)
    }

    // Callers exclude watched writes. Each lane needs a load and a
    // store, with one additional conversion for logic into a bit lane.
    fn copy_lanes(
        &mut self,
        src: AbsoluteAddr,
        dst: AbsoluteAddr,
        width: usize,
        lane: usize,
    ) -> Option<()> {
        let logic = self.layout.four_state && self.layout.is_4states[&src];
        let convert = logic && !self.layout.is_4states[&dst];
        if !copy_fits(self.b.built().instructions, width.div_ceil(lane), convert) {
            return None;
        }
        for bit in (0..width).step_by(lane) {
            let w = lane.min(width - bit);
            let reg = self.reg(w, logic);
            self.b.emit(I::Load(reg, stable(src), Static(bit), w));
            self.store_part(dst, Static(bit), w, reg)?;
        }
        Some(())
    }

    fn assign(&mut self, i: usize, e: &Expr) -> Option<()> {
        let dst = self.dest(i)?;
        if let Op::Read(src) = e.op
            && let src = self.source.addresses[src]
            && let Some(array) = self.layout.unpacked_arrays.get(&src)
            && let lane = array.element_width
            && lane != 0
            && lane <= 4096
            && e.width.is_multiple_of(lane)
            && self
                .layout
                .unpacked_arrays
                .get(&dst)
                .is_some_and(|other| other.element_width == lane)
            && self.layout.widths[&src] == e.width
            && self.layout.widths[&dst] == e.width
            && !self.source.watches.contains_key(&dst)
            && self.layout.offsets[&src] != self.layout.offsets[&dst]
        {
            // Unpacked elements are padded separately in the state image.
            return self.copy_lanes(src, dst, e.width, lane);
        }
        if e.width > 4096
            && let Op::Const(data, mask) = &e.op
            && self.layout.widths[&dst] == e.width
            && !self.layout.unpacked_arrays.contains_key(&dst)
            && !self.source.watches.contains_key(&dst)
            && (self.layout.four_state || mask.is_zero())
        {
            // Wide resets and packed initializers need no register
            // spanning the entire vector. Visit each limb only once.
            let logic = !mask.is_zero();
            let convert = logic && !self.layout.is_4states[&dst];
            if !copy_fits(self.b.built().instructions, e.width.div_ceil(64), convert) {
                return None;
            }
            let mut bits = data.iter_u64_digits();
            let mut unknown = mask.iter_u64_digits();
            for bit in (0..e.width).step_by(64) {
                let width = 64.min(e.width - bit);
                let keep = u64::MAX >> (64 - width);
                let value = bits.next().unwrap_or_default() & keep;
                let plane = unknown.next().unwrap_or_default() & keep;
                let r = self.reg(width, logic);
                self.b
                    .emit(I::Imm(r, SIRValue::new_four_state(value, plane)));
                self.store_part(dst, Static(bit), width, r)?;
            }
            return Some(());
        }
        if e.width > 4096
            && let Op::Read(src) = e.op
            && let src = self.source.addresses[src]
            && self.layout.widths[&src] == e.width
            && self.layout.widths[&dst] == e.width
            && !self.layout.unpacked_arrays.contains_key(&src)
            && !self.layout.unpacked_arrays.contains_key(&dst)
            && !self.source.watches.contains_key(&dst)
        {
            return self.copy_lanes(src, dst, e.width, 64);
        }
        let rhs = self.value(
            e,
            self.flow.stream.is_some() || matches!(e.op, Op::String(_)),
        )?;
        self.store(dst, rhs)
    }

    fn gated(&mut self, stmt: &Stmt, gate: &observer::Sensitivity<AbsoluteAddr>) -> Option<Unit> {
        use celox_frontend_core::watch::{GateInput, gate_on_input_change};
        let inputs = gate
            .inputs
            .iter()
            .map(|&(input, lsb, shadow)| {
                if self.layout.unpacked_arrays.contains_key(&input)
                    || self.layout.widths[&shadow] > 4096
                {
                    return None;
                }
                Some(GateInput {
                    input: stable(input),
                    lsb,
                    shadow: stable(shadow),
                    width: self.layout.widths[&shadow],
                    four_state: self.layout.four_state && self.layout.is_4states[&input],
                })
            })
            .collect::<Option<Vec<_>>>()?;
        if let Stmt::OnChange(_, body, _) = stmt {
            // A retained procedure rearms after its final write. The
            // entry snapshot is also its final snapshot if none of its
            // writes can change a watched input.
            if stmt.disarms_during_execution() {
                let mut overlaps = false;
                stmt.visit(&mut |_| {}, &mut |i| {
                    let at = self.layout.offsets[&self.source.addresses[i]];
                    overlaps |= gate
                        .inputs
                        .iter()
                        .any(|(addr, _, _)| self.layout.offsets[addr] == at);
                });
                if overlaps {
                    return None;
                }
            }
            for child in body {
                self.statement(child)?;
            }
        } else {
            self.statement(stmt)?;
        }
        Some(gate_on_input_change(
            &self.finish_unit()?,
            &inputs,
            &stable(gate.ran),
        ))
    }

    /// A counted loop reports a stalled index if the step left it
    /// unchanged. A known nonzero increment modulo the index width
    /// cannot stall. For a four-state index the comparison must prove
    /// it known on entry, and the body must preserve that fact.
    fn advances(&self, i: usize, test: &Expr, body: &[Stmt], step: &[Stmt]) -> bool {
        let [Stmt::Assign(dst, rhs)] = step else {
            return false;
        };
        let Op::Binary(BinaryOp::Add | BinaryOp::Sub, old, amount) = &rhs.op else {
            return false;
        };
        let address = self.source.addresses[i];
        let width = self.layout.widths[&address];
        if *dst != i
            || rhs.width != width
            || old.width != width
            || amount.width != width
            || !matches!(old.op,Op::Read(v) if v==i)
            || !matches!(&amount.op,Op::Const(v,m) if m.bits()==0 && (1..=width as u64).contains(&v.bits()))
        {
            return false;
        }
        if !self.layout.is_4states[&address] {
            return true;
        }
        let Op::Binary(BinaryOp::LtS | BinaryOp::LtU, left, right) = &test.op else {
            return false;
        };
        if !matches!(left.op,Op::Read(v) if v==i)
            || !matches!(right.op, Op::Const(..))
            || left.width != width
            || right.width != width
            || test.width != 1
        {
            return false;
        }
        let mut written = false;
        for stmt in body {
            stmt.visit(&mut |_| {}, &mut |v| {
                let dst = self.source.addresses[v];
                written |= self.layout.offsets[&dst] == self.layout.offsets[&address];
            });
        }
        !written
    }

    fn record(
        &mut self,
        site: usize,
        args: &[Expr],
        schema: &RuntimeSchema<AbsoluteAddr>,
    ) -> Option<()> {
        let meta = schema.runtime_event_sites.get(site)?;
        let mut values = args
            .iter()
            .map(|e| self.expr(e))
            .collect::<Option<Vec<_>>>()?;
        if meta.timestamp_arg {
            values.push(self.load(*schema.time_slots.first()?)?);
        }
        self.b.emit(I::RuntimeEvent {
            site_id: site.try_into().ok()?,
            args: values,
        });
        Some(())
    }

    fn statement(&mut self, s: &Stmt) -> Option<()> {
        match s {
            Stmt::Assign(i, e) => self.assign(*i, e)?,
            // The flush record precedes every arm of an always_comb
            // activation. The host still handles both maturity regions.
            // Exclude speculative calls and events that stop the caller.
            Stmt::Emit(site, args) if self.active.is_empty() => {
                let schema = self.schema?;
                let meta = schema.runtime_event_sites.get(*site)?;
                if meta.kind.is_fatal()
                    || meta.kind == RuntimeEventKind::Finish
                    || !matches!(
                        meta.deferred,
                        Some(
                            celox_design::DeferredSite::FlushPoint
                                | celox_design::DeferredSite::Action { .. }
                        )
                    )
                {
                    return None;
                }
                self.record(*site, args, schema)?;
            }
            Stmt::Store(i, pos, 1, rhs)
                if !matches!(pos.op, Op::Const(..) | Op::ElementOffset(..)) =>
            {
                let dst = self.dest(*i)?;
                let raw = self.expr(pos)?;
                let end = self.b.new_block();
                let at = self.guard_offset(pos, raw, self.layout.widths[&dst] - 1, end)?;
                let value = self.expr(rhs)?;
                let at = self.bit_offset(dst, at)?;
                self.store_part(dst, at, 1, value)?;
                self.b.seal_block(Term::Jump(end, vec![]));
                self.b.switch_to_block(end);
            }
            Stmt::Store(..) | Stmt::Parallel(_) => {
                let parts = std::slice::from_ref(s);
                // No conditional samples or dynamic offsets. Publication
                // below also proves every constant selection is in range.
                let stores = if let Stmt::Parallel(stores) = s {
                    stores.as_slice()
                } else {
                    parts
                };
                let eager = self.active.is_empty()
                    && stores.iter().all(|s| {
                        matches!(
                            s,
                            Stmt::Assign(..)
                                | Stmt::Store(
                                    _,
                                    Expr {
                                        op: Op::Const(..),
                                        ..
                                    },
                                    ..
                                )
                        )
                    });
                let mut values = Vec::new();
                updates::operands(parts, &mut |e| {
                    values.push(self.value(e, eager)?);
                    Some(())
                })?;
                self.publish(parts, &mut values.into_iter())?;
            }
            Stmt::Eval(e) => {
                self.expr(e)?;
            }
            Stmt::Loop {
                test,
                body,
                step,
                progress: Some((i, _)),
            } => {
                let celox_frontend_core::direct::LoopTest::Before(test) = test.as_ref() else {
                    return None;
                };
                if !self.advances(*i, test, body, step) {
                    return None;
                }
                let head = self.b.new_block();
                let enter = self.b.new_block();
                let exit = self.b.new_block();
                self.b.seal_block(Term::Jump(head, vec![]));
                self.b.switch_to_block(head);
                let value = self.expr(test)?;
                let cond = self.branch_bits(value);
                self.b.seal_block(Term::Branch {
                    cond,
                    true_block: (enter, vec![]),
                    false_block: (exit, vec![]),
                });
                self.b.switch_to_block(enter);
                for stmt in body.iter().chain(step) {
                    self.statement(stmt)?;
                }
                self.b.seal_block(Term::Jump(head, vec![]));
                self.b.switch_to_block(exit);
            }
            Stmt::Active(s) | Stmt::Blocking(s) => self.statement(s)?,
            Stmt::Block(stmts) | Stmt::Call(stmts) => {
                for s in stmts {
                    self.statement(s)?;
                }
            }
            Stmt::If(c, a, b) => {
                let condition = self.expr(c)?;
                let condition = self.branch_bits(condition);
                let yes = self.b.new_block();
                let no = self.b.new_block();
                let end = self.b.new_block();
                self.b.seal_block(Term::Branch {
                    cond: condition,
                    true_block: (yes, vec![]),
                    false_block: (no, vec![]),
                });
                for (entry, body) in [(yes, a), (no, b)] {
                    self.b.switch_to_block(entry);
                    for s in body {
                        self.statement(s)?;
                    }
                    self.b.seal_block(Term::Jump(end, vec![]));
                }
                self.b.switch_to_block(end);
            }
            _ => return None,
        }
        Some(())
    }

    // A SIR switch consumes one byte. Only dispatch the bytes that
    // address the continuation table, from the most significant down.
    fn switch(&mut self, resume: RegisterId, entries: &[celox_sir::BlockId]) {
        let shift = (entries.len() - 1).checked_ilog2().unwrap_or(0) as usize / 8 * 8;
        self.switch_byte(resume, entries, shift);
    }

    fn switch_byte(&mut self, resume: RegisterId, entries: &[celox_sir::BlockId], shift: usize) {
        let table = |selector, targets: &[celox_sir::BlockId]| Term::Switch {
            selector,
            default: targets[0],
            cases: targets
                .iter()
                .enumerate()
                .skip(1)
                .map(|(n, &target)| celox_sir::SIRSwitchCase {
                    value: n.into(),
                    target,
                })
                .collect(),
        };
        let byte = self.reg(8, false);
        self.b.emit(I::Slice(byte, resume, shift, 8));
        if shift == 0 {
            self.b.seal_block(table(byte, entries));
            return;
        }
        let size = 1usize << shift;
        let pages: Vec<_> = entries.chunks(size).map(|_| self.b.new_block()).collect();
        self.b.seal_block(table(byte, &pages));
        for (page, targets) in pages.into_iter().zip(entries.chunks(size)) {
            self.b.switch_to_block(page);
            self.switch_byte(resume, targets, shift - 8);
        }
    }

    fn backedge(
        &mut self,
        count: AbsoluteAddr,
        slots: &ProcessSlots<AbsoluteAddr>,
        entry: usize,
        target: celox_sir::BlockId,
    ) -> Option<()> {
        let old = self.load(count)?;
        let one = self.reg(16, false);
        self.b.emit(I::Imm(one, SIRValue::new(1u8)));
        let ticks = self.reg(16, false);
        self.b.emit(I::Binary(ticks, old, BinaryOp::Add, one));
        self.store(count, ticks)?;
        let suspend = self.b.new_block();
        self.b.seal_block(Term::Branch {
            cond: ticks,
            true_block: (target, vec![]),
            false_block: (suspend, vec![]),
        });
        self.b.switch_to_block(suspend);
        self.put(slots.resume, entry as u64)?;
        self.put(slots.status, ProcessStatus::Yield.code().into())?;
        self.b.seal_block(Term::Return);
        Some(())
    }

    fn process(
        &mut self,
        id: usize,
        kernels: &Arc<Vec<Kernel>>,
        slots: &ProcessSlots<AbsoluteAddr>,
        schema: &RuntimeSchema<AbsoluteAddr>,
    ) -> Option<Unit> {
        // A linked service holds a mutable heap borrow in its Eval frame.
        // Only a self-contained process can use the state-header pointer.
        // Probes for individual service expressions also leave this off.
        self.flow.heap_access = self.services.is_none();
        let k = &kernels[id];
        // Pure process compilation can update an unshared root directly.
        // Service probes and speculative calls must not enable draws.
        if self.services.is_none() && schema.process_frames[id].is_none() {
            self.flow.stream = k.random_slot.zip(k.random.map(|(_, seed)| seed));
        }
        let actions = &k.process.actions;
        let blocks: Vec<_> = (0..=actions.len()).map(|_| self.b.new_block()).collect();
        let mut entries = Vec::new();
        for pc in k.continuations.iter().copied() {
            // Flushing an inline NBA resumes before the RHS is sampled.
            let previous = pc.checked_sub(1);
            let target = if previous
                .and_then(|p| k.nonblocking.get(&p))
                .is_some_and(|nba| nba.pending.is_some())
            {
                blocks[pc - 1]
            } else if let Some(Action::Probe(i, expr)) = previous.and_then(|p| actions.get(p)) {
                let entry = self.b.new_block();
                let next = self.b.new_block();
                self.b.seal_block(Term::Jump(next, vec![]));
                self.b.switch_to_block(entry);
                self.sample_signal(*i, expr)?;
                self.put(slots.status, ProcessStatus::EventProbe.code().into())?;
                self.b.seal_block(Term::Return);
                self.b.switch_to_block(next);
                entry
            } else {
                blocks[pc]
            };
            entries.push(target);
        }
        entries.extend(k.loop_entries.iter().map(|&pc| blocks[pc]));
        let count = self.source.counters.get(&id).copied();
        if k.loop_count.is_none()
            && let Some(a) = count
        {
            self.put(a, 0)?;
        }
        let resume = self.load(slots.resume)?;
        self.switch(resume, &entries);
        for (pc, action) in actions.iter().enumerate() {
            self.b.switch_to_block(blocks[pc]);
            let next = blocks[pc + 1];
            let status = match action {
                Action::Eval(e) if self.services.is_some() => {
                    self.runtime_statement(&Stmt::Eval(e.clone()), false);
                    None
                }
                Action::Assign(i, e) if self.services.is_some() => {
                    self.runtime_statement(&Stmt::Assign(*i, e.clone()), false);
                    None
                }
                Action::Execute(s) | Action::ForceStore(s) if self.services.is_some() => {
                    self.runtime_statement(s, false);
                    None
                }
                Action::NewEvent(i) if self.services.is_some() => {
                    let i = *i;
                    self.service(move |e, _| {
                        let handle = e.backend.heap.new_event();
                        e.store(i, SIRValue::new(handle));
                        Ok(0)
                    });
                    None
                }
                Action::Pause(duration, inactive) if self.services.is_some() => {
                    let delay = k.delay;
                    let duration = duration.clone();
                    self.service(move |e, _| {
                        let amount = e.delay_ticks(&duration)?;
                        e.backend.set(delay, amount);
                        Ok(0)
                    });
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    Some(if *inactive {
                        ProcessStatus::InactiveDelay
                    } else {
                        ProcessStatus::Delay
                    })
                }
                Action::Nonblocking(..) if self.services.is_some() => {
                    let kernels = kernels.clone();
                    let queue = self.service(move |e, _| {
                        let k = &kernels[id];
                        e.stage_nba(&k.process.actions[pc], &k.nonblocking[&pc])
                            .map(u64::from)
                    });
                    let flush = self.b.new_block();
                    self.b.seal_block(Term::Branch {
                        cond: queue,
                        true_block: (flush, vec![]),
                        false_block: (next, vec![]),
                    });
                    self.b.switch_to_block(flush);
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    self.put(slots.delay, k.nonblocking[&pc].site as u64)?;
                    Some(ProcessStatus::Nba)
                }
                Action::Emit(site, args) if self.services.is_some() => {
                    self.runtime_statement(&Stmt::Emit(*site, args.clone()), false);
                    (schema.runtime_event_sites[*site].kind == RuntimeEventKind::Finish)
                        .then_some(ProcessStatus::Finish)
                }
                Action::Eval(e) => {
                    if let Op::Container(
                        celox_frontend_core::direct::ContainerMethod::Update {
                            opcode: celox_heap::containers::SET,
                            back: false,
                            pop: false,
                        },
                        layout,
                        args,
                    ) = &e.op
                    {
                        self.set_element(*layout, args)?;
                    } else {
                        self.expr(e)?;
                    }
                    None
                }
                Action::Sample(i, e) | Action::Probe(i, e) => {
                    self.sample_signal(*i, e)?;
                    None
                }
                Action::Assign(i, e) => {
                    self.assign(*i, e)?;
                    None
                }
                Action::Execute(s) | Action::ForceStore(s) => {
                    self.statement(s)?;
                    None
                }
                Action::Pause(duration, inactive) => {
                    // The SV frontend leaves a wider product when the runtime
                    // must check for overflow before converting to ticks.
                    if duration.width != 64 {
                        return None;
                    }
                    let raw = self.expr(duration)?;
                    let ticks =
                        if matches!(self.b.register(&raw), celox_sir::RegisterType::Logic { .. }) {
                            // Any unknown bit suppresses the whole delay.
                            let bits = self.reg(64, false);
                            self.b.emit(I::Unary(bits, UnaryOp::ToTwoState, raw));
                            let known = self.reg(1, false);
                            self.b.emit(I::Binary(known, raw, BinaryOp::EqCase, bits));
                            let zero = self.reg(64, false);
                            self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
                            let amount = self.reg(64, false);
                            self.b.emit(I::Mux(amount, known, bits, zero));
                            amount
                        } else {
                            raw
                        };
                    self.store(slots.delay, ticks)?;
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    Some(if *inactive {
                        ProcessStatus::InactiveDelay
                    } else {
                        ProcessStatus::Delay
                    })
                }
                Action::Delay(delay) => {
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    self.put(slots.delay, *delay)?;
                    Some(ProcessStatus::InactiveDelay)
                }
                Action::Wait(site) | Action::LevelWait(site) | Action::Pending(site) => {
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    let level = if matches!(action, Action::Wait(_)) {
                        0
                    } else {
                        celox_design::PROCESS_LEVEL_WAIT
                    };
                    self.put(slots.delay, *site as u64 | level)?;
                    Some(if matches!(action, Action::Pending(_)) {
                        ProcessStatus::Pending
                    } else {
                        ProcessStatus::Wait
                    })
                }
                Action::EndChild => Some(ProcessStatus::Done),
                Action::EndPostponed => Some(ProcessStatus::EventProbe),
                Action::Fork {
                    count,
                    join,
                    unseeded,
                } => {
                    let first = k.entry(pc + 1) as u64;
                    let mode = celox_frontend_core::process::fork_mode(*join, *unseeded);
                    self.put(slots.resume, first + u64::from(*count))?;
                    self.put(
                        slots.delay,
                        (first & 0xffff) | (u64::from(*count) << 16) | (mode << 32),
                    )?;
                    Some(if *join == celox_design::ForkJoin::Arm {
                        ProcessStatus::Arm
                    } else {
                        ProcessStatus::Fork
                    })
                }
                Action::EnterCall(_) => {
                    self.put(slots.resume, k.entry(pc + 2) as u64)?;
                    self.put(slots.delay, k.entry(pc + 1) as u64)?;
                    Some(ProcessStatus::EnterCall)
                }
                Action::ReturnCall => Some(ProcessStatus::ReturnCall),
                Action::LeaveCall => {
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    Some(ProcessStatus::LeaveCall)
                }
                // allocate_local also does nothing for a root without a frame.
                Action::Local(_) if schema.process_frames[id].is_none() => None,
                Action::Host(_)
                | Action::Testbench(_)
                | Action::Local(_)
                | Action::WaitFork
                | Action::DisableFork
                | Action::Yield
                | Action::PublishOutput
                | Action::DeferActive
                | Action::AssertionRegion { .. } => {
                    let resume = k.entry(pc + 1);
                    self.put(slots.resume, resume as u64)?;
                    Some(match action {
                        Action::Host(request) => {
                            self.put(slots.delay, *request)?;
                            ProcessStatus::HostRequest
                        }
                        Action::Testbench(_) => {
                            self.put(
                                slots.delay,
                                celox_design::HostRequestKind::Testbench
                                    .encode((resume - 1) as u32),
                            )?;
                            ProcessStatus::HostRequest
                        }
                        Action::Local(i) => {
                            self.put(slots.delay, *i as u64)?;
                            ProcessStatus::Local
                        }
                        Action::WaitFork => ProcessStatus::WaitFork,
                        Action::DisableFork => ProcessStatus::DisableFork,
                        Action::DeferActive => ProcessStatus::DeferActive,
                        Action::AssertionRegion { reactive: true } => {
                            ProcessStatus::AssertionReactive
                        }
                        Action::AssertionRegion { reactive: false } => {
                            ProcessStatus::AssertionObserved
                        }
                        Action::PublishOutput => ProcessStatus::PublishOutput,
                        _ => ProcessStatus::Yield,
                    })
                }
                Action::Nonblocking(dest, pos, width, rhs, Sample::Fixed(_), None, _) => {
                    let site = k.nonblocking.get(&pc)?.site;
                    let nba = schema
                        .nba_sites
                        .iter()
                        .filter(|s| s.process == id)
                        .nth(site)?;
                    let flush = self.b.new_block();
                    if let Some(flag) = nba.pending {
                        let pending = self.load(flag)?;
                        let sample = self.b.new_block();
                        self.b.seal_block(Term::Branch {
                            cond: pending,
                            true_block: (flush, vec![]),
                            false_block: (sample, vec![]),
                        });
                        self.b.switch_to_block(sample);
                    }
                    let value = if let Sample::Dynamic(offset) = pos {
                        let total = self.layout.widths[&self.source.addresses[*dest]];
                        self.sample_nba_part(offset, total, *width, rhs, nba.position?, next)?
                    } else {
                        self.value(rhs, self.flow.stream.is_some())?
                    };
                    self.store(nba.value, value)?;
                    if let Some(flag) = nba.pending {
                        self.put(flag, 1)?;
                        self.b.seal_block(Term::Jump(next, vec![]));
                    } else {
                        self.b.seal_block(Term::Jump(flush, vec![]));
                    }
                    self.b.switch_to_block(flush);
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    self.put(slots.delay, site as u64)?;
                    Some(ProcessStatus::Nba)
                }
                Action::IfFalse(e, target) => {
                    let cond = self.test(e)?;
                    self.b.seal_block(Term::Branch {
                        cond,
                        true_block: (next, vec![]),
                        false_block: (*blocks.get(*target)?, vec![]),
                    });
                    continue;
                }
                Action::Jump(target) | Action::Postponed(target) => {
                    // A jump straight to a suspension cannot spin in the
                    // kernel. Avoid a spurious Yield exit on edge waiters.
                    if *target <= pc
                        && matches!(action, Action::Jump(_))
                        && !matches!(actions[*target], Action::Wait(_) | Action::Delay(_))
                    {
                        let entry = k.continuations.len()
                            + k.loop_entries.iter().position(|t| t == target)?;
                        self.backedge(count?, slots, entry, blocks[*target])?;
                    } else {
                        self.b.seal_block(Term::Jump(*blocks.get(*target)?, vec![]));
                    }
                    continue;
                }
                Action::Emit(site, args) => {
                    let meta = schema.runtime_event_sites.get(*site)?;
                    if meta.kind.is_fatal() || meta.deferred.is_some() {
                        return None;
                    }
                    self.record(*site, args, schema)?;
                    (meta.kind == RuntimeEventKind::Finish).then_some(ProcessStatus::Finish)
                }
                Action::Stop => {
                    self.put(slots.resume, k.entry(pc + 1) as u64)?;
                    Some(ProcessStatus::Stop)
                }
                Action::Finish => Some(ProcessStatus::Finish),
                Action::Exit => Some(ProcessStatus::Exit),
                // Dynamic updates and heap allocation use the linked forms above.
                Action::NewEvent(_) | Action::Nonblocking(..) => return None,
            };
            if let Some(status) = status {
                self.put(slots.status, status.code().into())?;
                self.b.seal_block(Term::Return);
            } else {
                self.b.seal_block(Term::Jump(next, vec![]));
            }
        }
        self.b.switch_to_block(blocks[actions.len()]);
        if k.process.repeats {
            if let Some(a) = count {
                self.backedge(a, slots, 0, blocks[0])?;
            } else {
                self.b.seal_block(Term::Jump(blocks[0], vec![]));
            }
        } else {
            self.put(slots.status, ProcessStatus::Done.code().into())?;
            self.b.seal_block(Term::Return);
        }
        self.finish_unit()
    }
    // All writers of each compared signal belong to the same batch.
    // Snapshot just before its first writer and compare after its last.
    fn feedback_pass(&mut self, body: &[Stmt], signals: &[usize]) -> Option<RegisterId> {
        let mut saved = Vec::with_capacity(signals.len());
        for &i in signals {
            let a = self.source.addresses[i];
            saved.push((a, self.load(a)?));
        }
        for stmt in body {
            self.statement(stmt)?;
            if !feedback_fits(self.b.built().instructions, signals.len()) {
                return None;
            }
        }
        // Case comparison includes both planes, even when only a mask
        // bit or the distinction between X and Z changed.
        let mut changed = self.reg(1, false);
        self.b.emit(I::Imm(changed, SIRValue::new(0u8)));
        for (a, prev) in saved {
            let now = self.load(a)?;
            let neq = self.reg(1, false);
            self.b.emit(I::Binary(neq, prev, BinaryOp::NeCase, now));
            let bits = self.reg(1, false);
            self.b.emit(I::Binary(bits, changed, BinaryOp::Or, neq));
            changed = bits;
        }
        Some(changed)
    }

    fn feedback_pending(
        &mut self,
        body: &[Stmt],
        batches: &[FeedbackBatch],
        mut pending: RegisterId,
    ) -> Option<RegisterId> {
        for (n, (parts, batch)) in body.chunks(FEEDBACK_BATCH).zip(batches).enumerate() {
            let bit = 1u64 << n;
            let flag = self.reg(64, false);
            self.b.emit(I::Imm(flag, SIRValue::new(bit)));
            let current = if batch.calls {
                let required = self.reg(64, false);
                self.b
                    .emit(I::Binary(required, pending, BinaryOp::Or, flag));
                required
            } else {
                pending
            };
            let run = self.reg(64, false);
            self.b.emit(I::Binary(run, current, BinaryOp::And, flag));
            let execute = self.b.new_block();
            let next = self.reg(64, false);
            let join = self.b.new_block_with(vec![next]);
            self.b.seal_block(Term::Branch {
                cond: run,
                true_block: (execute, vec![]),
                false_block: (join, vec![pending]),
            });
            self.b.switch_to_block(execute);
            let changed = self.feedback_pass(parts, &batch.signals)?;
            // Revisit the writer on a change too. This keeps the number
            // of loop iterations and the oscillation limit unchanged.
            let active = self.reg(64, false);
            self.b.emit(I::Imm(
                active,
                SIRValue::new(batch.forward | batch.readers | bit),
            ));
            let quiet = self.reg(64, false);
            self.b.emit(I::Imm(quiet, SIRValue::new(batch.forward)));
            let wake = self.reg(64, false);
            self.b.emit(I::Mux(wake, changed, active, quiet));
            let rest = self.reg(64, false);
            self.b.emit(I::Binary(rest, current, BinaryOp::Xor, flag));
            let merged = self.reg(64, false);
            self.b.emit(I::Binary(merged, rest, BinaryOp::Or, wake));
            self.b.seal_block(Term::Jump(join, vec![merged]));
            self.b.switch_to_block(join);
            pending = next;
        }
        Some(pending)
    }

    fn feedback(
        &mut self,
        body: &[Stmt],
        group: &celox_frontend_core::direct::Feedback,
        batches: Option<&[FeedbackBatch]>,
    ) -> Option<Unit> {
        let remaining = self.reg(16, false);
        let budget = self.reg(16, false);
        self.b.emit(I::Imm(budget, SIRValue::new(FEEDBACK_LIMIT)));
        let mut args = vec![remaining];
        let mut first = vec![budget];
        if batches.is_some() {
            args.push(self.reg(64, false));
            first.push(self.load(self.source.service_slot)?);
        }
        let pending = args.get(1).copied();
        let head = self.b.new_block_with(args);
        let check = self.b.new_block();
        let done = self.b.new_block();
        let fail = self.b.new_block();
        self.b.seal_block(Term::Jump(head, first));
        self.b.switch_to_block(head);
        let changed = match batches {
            Some(plan) => self.feedback_pending(body, plan, pending?)?,
            None => self.feedback_pass(body, &group.signals)?,
        };
        if self.b.built().instructions > MAX_EXPR_INSTRUCTIONS - 2 {
            return None;
        }
        self.b.seal_block(Term::Branch {
            cond: changed,
            true_block: (check, vec![]),
            false_block: (done, vec![]),
        });
        self.b.switch_to_block(check);
        let one = self.reg(16, false);
        self.b.emit(I::Imm(one, SIRValue::new(1u8)));
        let ticks = self.reg(16, false);
        self.b.emit(I::Binary(ticks, remaining, BinaryOp::Sub, one));
        self.b.seal_block(Term::Branch {
            cond: ticks,
            true_block: (
                head,
                if batches.is_some() {
                    vec![ticks, changed]
                } else {
                    vec![ticks]
                },
            ),
            false_block: (fail, vec![]),
        });
        self.b.switch_to_block(fail);
        self.b.seal_block(Term::Error(1));
        self.b.switch_to_block(done);
        self.finish_unit()
    }

    fn finish_unit(&mut self) -> Option<Unit> {
        let mut unit = self.b.flush_eu()?;
        // A forever loop, jump or finish can make the lexical end of
        // the procedure unreachable, even with every resume as a root.
        let mut reachable = crate::HashSet::default();
        let mut work = vec![unit.entry_block_id];
        while let Some(id) = work.pop() {
            if reachable.insert(id) {
                work.extend(celox_sir::cfg::terminator_successors(
                    &unit.blocks[&id].terminator,
                ));
            }
        }
        unit.blocks.retain(|id, _| reachable.contains(id));
        Some(unit)
    }
}

/// All input here is immutable. Only the simulation thread owns the values,
/// pending writes, and scheduler queues.
struct Job {
    source: Source,
    runtime: Arc<RuntimeProgram>,
    observer: Arc<Observer>,
    comb: Arc<Vec<Stmt>>,
    feedback: Vec<celox_frontend_core::direct::Feedback>,
    domains: Vec<Arc<Vec<Stmt>>>,
    kernels: Arc<Vec<Kernel>>,
    functions: Arc<HashMap<usize, Function>>,
    expressions: Arc<Vec<(SignalSlot, Expr)>>,
}

impl Job {
    /// Kernels with dynamic locals need the activation service even in a
    /// compiled time loop. During whole-design promotion, compile those
    /// workloads one entry at a time. This keeps the direct worker from
    /// building a second scheduler and materializing every cold body.
    fn entries_only(&self) -> bool {
        self.source.native_pending
            && self
                .runtime
                .runtime_schema
                .process_frames
                .iter()
                .flatten()
                .any(|frame| !frame.locals.is_empty())
    }

    /// Watch instrumentation reads the old output and its counter before
    /// storing either one. With one unconditional assignment, no early
    /// reader and no feedback, repeating that assignment cannot advance
    /// the counter. Keep gated, aliased and multiply driven storage eager.
    fn idempotent_observations(&self, layout: &MemoryLayout) -> crate::HashSet<AbsoluteAddr> {
        let address = |i: usize| self.source.addresses[i];
        let mut reads = crate::HashSet::default();
        let mut writes = HashMap::default();
        let mut candidates = crate::HashSet::default();
        for (index, stmt) in self.comb.iter().enumerate() {
            stmt.visit(
                &mut |i| {
                    reads.insert(address(i));
                },
                &mut |i| {
                    *writes.entry(address(i)).or_insert(0usize) += 1;
                },
            );
            if let Stmt::Assign(i, _) = stmt
                && !self.source.gates.contains_key(&index)
                && !reads.contains(&address(*i))
                && self.source.watches.contains_key(&address(*i))
                && !self.source.slices.contains_key(&address(*i))
            {
                candidates.insert(address(*i));
            }
        }
        let mut aliases = HashMap::default();
        for &offset in layout.offsets.values() {
            *aliases.entry(offset).or_insert(0usize) += 1;
        }
        let mut result = crate::HashSet::default();
        for signal in candidates {
            let watch = &self.source.watches[&signal];
            if writes.get(&signal) == Some(&1)
                && watch.gated.is_empty()
                && layout
                    .offsets
                    .get(&signal)
                    .is_some_and(|offset| aliases[offset] == 1)
            {
                result.insert(signal);
                result.extend(watch.counters.iter().map(|(_, c)| c.absolute_addr()));
            }
        }
        result
    }

    fn compiler<'a>(&'a self, layout: &'a MemoryLayout) -> Compiler<'a> {
        Compiler {
            keep_unknown: layout.four_state,
            schema: Some(&self.runtime.runtime_schema),
            functions: &self.functions,
            active: Vec::new(),
            services: None,
            flow: Default::default(),
            source: &self.source,
            layout,
            observer: &self.observer,
            b: SIRBuilder::new(),
        }
    }

    fn feedback_unit(
        &self,
        layout: &MemoryLayout,
        group: &celox_frontend_core::direct::Feedback,
    ) -> Option<Unit> {
        // The snapshot lives across every statement in the component.
        // Bound its words per logic plane, allowing a few wide buses
        // without admitting an unbounded number of live registers.
        if group.range.len() > 512
            || group.signals.is_empty()
            || group.signals.len() > 512
            || group.range.clone().any(|i| self.observer.sensitive(i))
        {
            return None;
        }
        let mut words = 0;
        for &i in &group.signals {
            let addr = self.source.addresses[i];
            let width = layout.widths[&addr];
            if !(1..=4096).contains(&width) || layout.unpacked_arrays.contains_key(&addr) {
                return None;
            }
            words += width.div_ceil(64);
        }
        if words > 512 {
            return None;
        }
        // These drivers run in source order. Use the same statement
        // compiler as a normal combinational pass, including immediate
        // writes to loop variables. There is no separate sampling phase.
        let body = &self.comb[group.range.clone()];
        if let Some(batches) = self.feedback_batches(layout, body, &group.signals)
            && let Some(unit) = self.compiler(layout).feedback(body, group, Some(&batches))
        {
            return Some(unit);
        }
        self.compiler(layout).feedback(body, group, None)
    }

    /// A selected entry retains its original process or event ordinal.
    /// Its units and private services are installed together. Only a full
    /// build can publish a scheduler.
    fn prepare(
        &self,
        layout: &MemoryLayout,
        cancel: &crate::backend::compile_cancel::CompileCancel,
        selected: Option<EntryKey>,
    ) -> Units {
        let runtime = self.runtime.as_ref();
        let compiler = || self.compiler(layout);
        let linked = || Compiler {
            services: Some(Vec::new()),
            ..compiler()
        };
        let mut units = Units::default();
        let range = |index: Option<usize>, len: usize| match (selected, index) {
            (None, _) => 0..len,
            (_, Some(i)) if i < len => i..i + 1,
            _ => 0..0,
        };
        let mut sir = SirProgram {
            updates: Default::default(),
            processes: Vec::new(),
            functions: Vec::new(),
            parallel: None,
        };
        let schema = &runtime.runtime_schema;
        let mut runtime_processes = crate::HashSet::default();
        let mut complete = selected.is_none()
            && self.expressions.is_empty()
            && schema.scheduler.is_some()
            && schema.sample_shadows.iter().all(|(src, _)| {
                layout.widths[src] <= 4096 && !layout.unpacked_arrays.contains_key(src)
            })
            && runtime.testbench.is_none();
        // Preserve driver boundaries for incremental scheduling. Large
        // designs still batch to bound the planning cost. Standalone Comb
        // compilation coalesces these units in compile_direct_comb.
        let split_drivers = complete
            && self.feedback.is_empty()
            && (64..=1024).contains(&self.comb.len())
            && schema.processes.len() < 64;
        let mut comb = compiler();
        let prepare_comb = matches!(selected, None | Some(EntryKey::Comb));
        let pure = prepare_comb
            && self.feedback.is_empty()
            && self.comb.iter().enumerate().all(|(i, s)| {
                if cancel.is_cancelled() {
                    return false;
                }
                if let Some(gate) = self.source.gates.get(&i) {
                    sir.updates.observe.extend(comb.finish_unit());
                    comb = compiler();
                    let Some(unit) = comb.gated(s, gate) else {
                        return false;
                    };
                    sir.updates.observe.push(unit);
                    comb = compiler();
                } else if comb.statement(s).is_none() {
                    return false;
                }
                if split_drivers || comb.b.built().instructions >= MAX_EXPR_INSTRUCTIONS / 2 {
                    sir.updates.observe.extend(comb.finish_unit());
                    comb = compiler();
                }
                true
            });
        if pure {
            sir.updates.observe.extend(comb.finish_unit());
        } else if prepare_comb && !cancel.is_cancelled() {
            let mut c = linked();
            let group = c.runtime_comb(self);
            // An entire feedback component is one observation. When all
            // its drivers and the rest of the pass are native, the same
            // units can run inside the scheduler without a service frame.
            if c.services.as_ref().is_some_and(Vec::is_empty) {
                sir.updates.observe = group;
            } else {
                complete = false;
                sir.updates.observe.clear();
                units.link_group(EntryKey::Comb, group, c);
            }
        }
        let event = match selected {
            Some(EntryKey::EvalOnly(id) | EntryKey::EvalApply(id)) => Some(id),
            _ => None,
        };
        // Aliases that project onto the same address have independent
        // entry points even though the schedule has one canonical body.
        let mut seen = crate::HashSet::default();
        let share = complete
            && runtime
                .design
                .events
                .ordered_events
                .iter()
                .all(|&addr| seen.insert(addr));
        for id in range(event, self.domains.len()) {
            let domain = &self.domains[id];
            if cancel.is_cancelled() {
                units.detach_groups(&mut sir);
                return units;
            }
            let event = runtime.design.events.ordered_events[id];
            // The scheduler and the direct time loop share exactly the
            // same sample and publish entries. A different domain or a
            // feedback group cannot force this one through per-write calls.
            let transition = if matches!(selected, Some(EntryKey::EvalOnly(_))) {
                // A split edge never needs a combined transition.
                Some(Vec::new())
            } else {
                compiler().edge(id, domain, UpdateEntry::Transition)
            };
            let needs_transition = transition.is_none();
            if let Some(body) = transition {
                if !matches!(selected, Some(EntryKey::EvalApply(_)))
                    && let Some(slots) = self.source.shadows.get(id)
                    && let Some(sample) = compiler().edge(id, domain, UpdateEntry::Sample)
                    && let Some(publish) = compiler().edge(id, domain, UpdateEntry::Publish)
                    && ((!sample.is_empty() && !publish.is_empty() && !slots.is_empty())
                        || domain.is_empty())
                {
                    let paired = !sample.is_empty() && !publish.is_empty() && !slots.is_empty();
                    if paired {
                        units.paired.insert(id, Arc::new(slots.clone()));
                    }
                    for (key, entry, group, standalone) in [
                        (EntryKey::EvalApply(id), UpdateEntry::Transition, body, true),
                        (EntryKey::EvalOnly(id), UpdateEntry::Sample, sample, paired),
                        (EntryKey::Apply(id), UpdateEntry::Publish, publish, paired),
                    ] {
                        if complete {
                            if standalone && !group.is_empty() {
                                units.groups.insert(
                                    key,
                                    if share {
                                        DirectGroup::Event(event, entry)
                                    } else {
                                        DirectGroup::Owned(group.clone())
                                    },
                                );
                            }
                            sir.updates
                                .events
                                .entry(event)
                                .or_default()
                                .set(entry, group);
                        } else if standalone && !group.is_empty() {
                            units.groups.insert(key, DirectGroup::Owned(group));
                        }
                    }
                    continue;
                }
                if !body.is_empty() {
                    units
                        .groups
                        .insert(EntryKey::EvalApply(id), DirectGroup::Owned(body));
                }
                if matches!(selected, Some(EntryKey::EvalApply(_))) {
                    continue;
                }
            }
            complete = false;
            let mut sample = linked();
            for s in domain.iter() {
                sample.runtime_statement(s, true);
            }
            if matches!(selected, Some(EntryKey::EvalApply(_))) {
                units.link(EntryKey::EvalApply(id), sample);
                continue;
            }
            let key = EntryKey::EvalOnly(id);
            units.link(key, sample);
            if needs_transition && let Some(code) = units.groups.get(&key) {
                let entry = EntryKey::EvalApply(id);
                units.groups.insert(entry, code.clone());
                units.services.insert(entry, units.services[&key].clone());
            }
        }
        let process = match selected {
            Some(EntryKey::Process(id)) => Some(id),
            _ => None,
        };
        for id in range(process, self.kernels.len()) {
            if cancel.is_cancelled() {
                units.detach_groups(&mut sir);
                return units;
            }
            let key = EntryKey::Process(id);
            let unit = compiler()
                .process(id, &self.kernels, &schema.processes[id], schema)
                .unwrap_or_else(|| {
                    // Only this kernel needs the private service table.
                    // Other kernels can run up to its wakeup.
                    runtime_processes.insert(id);
                    let mut c = linked();
                    let unit = c
                        .process(id, &self.kernels, &schema.processes[id], schema)
                        .expect("bound process has full runtime services");
                    units.link_services(key, c);
                    unit
                });
            let group = if complete {
                debug_assert_eq!(id, sir.processes.len());
                sir.processes.push(unit);
                DirectGroup::Process(id)
            } else {
                DirectGroup::Owned(vec![unit])
            };
            units.groups.insert(key, group);
        }
        let expression = process.and_then(|id| id.checked_sub(self.kernels.len()));
        for index in range(expression, self.expressions.len()) {
            let (dst, expr) = &self.expressions[index];
            let mut c = linked();
            let (dst, expr) = (*dst, expr.clone());
            c.service(move |e, _| {
                let value = e.expr(&expr)?;
                e.store_signal(dst, value);
                Ok(0)
            });
            units.link(EntryKey::Process(self.kernels.len() + index), c);
        }
        if !self.comb.is_empty() && !sir.updates.observe.is_empty() {
            units.groups.insert(EntryKey::Comb, DirectGroup::Observe);
        }
        if complete && !cancel.is_cancelled() {
            // Direct JIT compiles unpartitioned combinational and process units;
            // do not advertise direct-interpreter settle partitions to the
            // generated scheduler, which would skip dirty-flag snapshots.
            let (sched_runtime, sched_layout) =
                if runtime.runtime_schema.settle_partitions.is_some() || layout.settle.is_some() {
                    let mut rt = runtime.clone();
                    rt.runtime_schema.settle_partitions = None;
                    let mut lay = layout.clone();
                    lay.settle = None;
                    (rt, lay)
                } else {
                    (runtime.clone(), layout.clone())
                };
            let mut laid_out = LaidOutProgram::from_layout(sir, sched_runtime, sched_layout);
            laid_out.runtime_processes = runtime_processes;
            if split_drivers && !self.source.watches.is_empty() {
                laid_out.idempotent_observations = self.idempotent_observations(layout);
            }
            laid_out.wait_flags = self.source.wait_flags.clone();
            if crate::scheduler::bind_direct_scheduler(&mut laid_out) {
                let runtime = laid_out.runtime();
                units.schedule = Some(Box::new(Schedule::derive(
                    &runtime.design,
                    &runtime.runtime_schema,
                )));
                let shared = Arc::new(laid_out);
                units.shared_inputs = Some(shared.clone());
                units.pending_scheduler = Some(shared);
            } else {
                units.detach_groups(&mut laid_out.sir);
            }
        } else {
            units.detach_groups(&mut sir);
        }
        units
    }
}

// Leave the dependency index in charge of driver order and change
// propagation. Compile only the selected assignment, never the entire
// fanout of the signal that caused it to run.
impl Eval<'_> {
    pub(super) fn sparse_feedback(
        &mut self,
        group: &celox_frontend_core::direct::Feedback,
        cache: Option<&comb_cache::Cache>,
    ) -> Option<Exec> {
        let Compilation::Ready(units) = self.backend.direct_units.as_deref()? else {
            return None;
        };
        let job = &units.sparse.as_ref()?.job;
        // The sparse schedule stops before the component. No individual
        // driver in this range can use the same entry.
        let runtime = self.backend.hotspots.as_mut()?;
        // A standalone feedback entry cannot call a runtime service.
        // Borrow the private service slot to pass the initial mask, then
        // restore it before the next driver or checkpoint, even on error.
        let memory = &mut self.backend.memory;
        let count = group.range.len();
        let saved = if (32..=64 * FEEDBACK_BATCH).contains(&count) {
            let offset = self.backend.layout.offsets[&job.source.service_slot];
            let old = read_lane_plane(memory.as_slice(), offset, 0, 64);
            let bits = match cache {
                Some(c) => c.feedback_mask(group.range.clone(), FEEDBACK_BATCH),
                None => u64::MAX >> (64 - count.div_ceil(FEEDBACK_BATCH)),
            };
            memory.write_bytes(offset, &bits.to_le_bytes());
            Some((offset, old))
        } else {
            None
        };
        let result = runtime.run_driver(
            group.range.start,
            true,
            memory.as_mut_slice(),
            #[cfg(target_arch = "x86_64")]
            || None,
            || job.feedback_unit(&self.backend.layout, group),
        );
        if let Some((offset, old)) = saved {
            memory.write_bytes(offset, &old.to_le_bytes());
        }
        result
    }

    pub(super) fn sparse_driver(&mut self, index: usize, stmt: &Stmt) -> Option<Exec> {
        // A block is one driver. Its conditional writes must see all
        // earlier stores, and its listeners run only after the last one.
        let expensive = match stmt {
            Stmt::Assign(_, rhs) => rhs.width > 64,
            Stmt::Parallel(_) => false,
            Stmt::Block(_) | Stmt::Store(..) | Stmt::If(..) => true,
            _ => return None,
        };
        let Compilation::Ready(units) = self.backend.direct_units.as_deref()? else {
            return None;
        };
        let source = &units.sparse.as_ref()?.job.source;
        let runtime = self.backend.hotspots.as_mut()?;
        #[cfg(target_arch = "x86_64")]
        let extent = self.backend.memory.len_words() * 8;
        runtime.run_driver(
            index,
            expensive,
            self.backend.memory.as_mut_slice(),
            #[cfg(target_arch = "x86_64")]
            || {
                if self.backend.layout.trace.is_some() || self.backend.layout.settle.is_some() {
                    return None;
                }
                driver::compile(
                    self.signals,
                    self.observer,
                    index,
                    stmt,
                    extent,
                    self.backend.four_state,
                )
            },
            || {
                if self.observer.sensitive(index) {
                    return None;
                }
                // The shared compiler preserves blocking order in a block
                // and samples all sources of a parallel scatter together.
                // Bound the preflight work as well as the emitted code.
                let limit = MAX_EXPR_INSTRUCTIONS / 8;
                comb_cache::native_driver(stmt, self.functions, self.observer, limit)?;
                let mut compiler = Compiler {
                    keep_unknown: self.backend.layout.four_state,
                    schema: None,
                    functions: self.functions,
                    active: Vec::new(),
                    services: None,
                    flow: Default::default(),
                    source,
                    layout: &self.backend.layout,
                    observer: self.observer,
                    b: SIRBuilder::new(),
                };
                compiler.statement(stmt)?;
                compiler.finish_unit()
            },
        )
    }
}

impl Units {
    fn submit(&mut self, key: EntryKey, runtime: &mut HotspotRuntime) {
        runtime.submit_direct(key, &mut self.groups, |group| {
            group.materialize(self.shared_inputs.as_ref().map(|program| &program.sir))
        });
    }

    // If there is no scheduler, or compilation has released its last
    // reference, ordinary entries can own their inputs outright.
    fn detach_groups(&mut self, sir: &mut SirProgram) {
        // Demanded groups have left the table. Give each remaining
        // process its original unit, preserving the kernel's ordinal.
        for (id, unit) in std::mem::take(&mut sir.processes).into_iter().enumerate() {
            if let Some(group @ DirectGroup::Process(_)) =
                self.groups.get_mut(&EntryKey::Process(id))
            {
                *group = DirectGroup::Owned(vec![unit]);
            }
        }
        for group in self.groups.values_mut() {
            let owned = match group {
                DirectGroup::Owned(_) | DirectGroup::Process(_) => continue,
                DirectGroup::Observe => std::mem::take(&mut sir.updates.observe),
                DirectGroup::Event(signal, entry) => sir
                    .updates
                    .events
                    .get_mut(signal)
                    .and_then(|entries| entries.take(*entry))
                    .expect("scheduled event"),
            };
            *group = DirectGroup::Owned(owned);
        }
    }

    fn request(&mut self, key: EntryKey, runtime: &mut HotspotRuntime) {
        let Some(sparse) = &mut self.sparse else {
            return;
        };
        if sparse.pending.is_some() || sparse.requested.contains(&key) {
            return;
        }
        if let EntryKey::Process(id) = key
            && let Some(kernel) = sparse.job.kernels.get(id)
            && runtime.defer_sparse_process(id, kernel.process.actions.len())
        {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let job = sparse.job.clone();
        if runtime.plan_direct(
            key,
            Box::new(move |layout, cancel| {
                let selected = (key != EntryKey::Comb || job.entries_only()).then_some(key);
                let mut units = job.prepare(layout, cancel, selected);
                if selected.is_none() {
                    // Promotion must not replace services or shadows of active
                    // entries. They can have uncommitted samples in the image.
                    units.groups.retain(|k, _| *k == EntryKey::Comb);
                    units.services.retain(|k, _| *k == EntryKey::Comb);
                    units.paired.clear();
                }
                let _ = tx.send(units);
            }),
        ) {
            sparse.requested.insert(key);
            sparse.pending = Some(rx);
        }
    }

    #[inline]
    fn poll_plan(&mut self, runtime: &mut HotspotRuntime, comb_warmup: usize) {
        self.install_ready();
        if comb_warmup == 0
            && let Some(scheduler) = self.pending_scheduler.take()
        {
            runtime.start_scheduler(&scheduler);
        }
        // Reclaim the scheduler metadata when this is the last owner,
        // moving any still unrequested groups out without a copy.
        if self
            .shared_inputs
            .as_ref()
            .is_some_and(|p| Arc::strong_count(p) == 1)
        {
            self.release_inputs();
        }
    }

    #[inline(never)]
    fn release_inputs(&mut self) {
        let Some(mut shared) = self.shared_inputs.take() else {
            return;
        };
        if let Some(program) = Arc::get_mut(&mut shared) {
            self.detach_groups(&mut program.sir);
        } else {
            self.shared_inputs = Some(shared);
        }
    }

    fn install_ready(&mut self) {
        let Some(sparse) = &mut self.sparse else {
            return;
        };
        let Some(rx) = &sparse.pending else { return };
        let plan = match rx.try_recv() {
            Ok(plan) => plan,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                sparse.pending = None;
                return;
            }
        };
        sparse.pending = None;
        self.groups.extend(plan.groups);
        self.paired.extend(plan.paired);
        self.services.extend(plan.services);
        if plan.pending_scheduler.is_some() {
            self.schedule = plan.schedule;
            self.shared_inputs = plan.shared_inputs;
            self.pending_scheduler = plan.pending_scheduler;
        }
    }

    fn link(&mut self, key: EntryKey, mut c: Compiler<'_>) {
        if let Some(unit) = c.finish_unit() {
            self.insert(key, unit, c);
        }
    }
    fn insert(&mut self, key: EntryKey, unit: Unit, c: Compiler<'_>) {
        self.link_group(key, vec![unit], c);
    }
    fn link_group(&mut self, key: EntryKey, group: Vec<Unit>, c: Compiler<'_>) {
        if group.is_empty() {
            return;
        }
        self.groups.insert(key, DirectGroup::Owned(group));
        self.link_services(key, c);
    }
    fn link_services(&mut self, key: EntryKey, c: Compiler<'_>) {
        self.services.insert(
            key,
            Arc::new(Services::new(c.services.unwrap(), c.source.service_slot)),
        );
    }
}
impl InterpBackend {
    #[cfg(target_arch = "x86_64")]
    pub(in crate::backend) fn can_prepare_direct_entries(&self) -> bool {
        self.can_prepare_clocks() && self.direct.as_ref().is_some_and(|p| p.comb_warmup != 0)
    }

    #[cfg(target_arch = "x86_64")]
    fn can_prepare_clocks(&self) -> bool {
        self.emit_triggers
            && self.four_state
            && self.layout.trace.is_none()
            && self.layout.settle.is_none()
            && self
                .direct
                .as_ref()
                .is_some_and(|program| !program.domains.is_empty())
    }

    pub(crate) fn start_direct_jit(
        &mut self,
        options: &SimulatorOptions,
        runtime: Arc<RuntimeProgram>,
    ) -> Result<(), SimulatorError> {
        #[cfg(target_arch = "x86_64")]
        let prepare = self.can_prepare_clocks();
        let image_words = self.direct_hotspot_words();
        let Some(program) = self.direct.as_mut() else {
            return Ok(());
        };
        let Some(source) = program.jit.take() else {
            return Ok(());
        };
        let job = Job {
            source,
            runtime,
            observer: program.observer.clone(),
            comb: program.comb.clone(),
            feedback: program.feedback.clone(),
            domains: program.domains.iter().map(|d| d.body.clone()).collect(),
            kernels: program.kernels.clone(),
            functions: program.functions.clone(),
            expressions: program.expressions.clone(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        // The Rust service kernel accesses the semantic image only. Its
        // temporaries live on the Rust stack and need no native scratch space.
        let mut options = options.clone();
        let floor = self
            .layout
            .embedded_scratch()
            .map_or(self.memory.len_words() * 8, |r| r.start);
        options.x86_options = options.x86_options.with_native_callees([floor]);
        // The worker may prepare clock entries while the simulator runs
        // the initial blocks. Only immutable layout and plan data cross
        // this boundary. The live masks stay in the simulation image.
        #[cfg(target_arch = "x86_64")]
        let mut warmup = prepare
            .then(|| warmup::Inputs::new(program, &job.source.shadows, image_words * 8))
            .flatten();
        self.hotspots = Some(
            HotspotRuntime::with_setup(&self.layout, &options, move |layout, cancel, _options| {
                let units = if !job.entries_only() && comb_warmup(job.comb.len()) == 0 {
                    // On a dense plan the full scheduler occupies the worker.
                    // Publish the short clock pairs first, while the direct
                    // simulator is still running the initial blocks.
                    #[cfg(target_arch = "x86_64")]
                    if let Some(inputs) = warmup.take() {
                        inputs.prepare(&job, layout, cancel, _options);
                    }
                    job.prepare(layout, cancel, None)
                } else {
                    Units {
                        sparse: Some(Box::new(Sparse {
                            job: Arc::new(job),
                            requested: Default::default(),
                            #[cfg(target_arch = "x86_64")]
                            tried_scalar: Default::default(),
                            #[cfg(target_arch = "x86_64")]
                            warmup: warmup
                                .as_ref()
                                .map(|w| w.entries.clone())
                                .unwrap_or_default(),
                            pending: None,
                        })),
                        ..Units::default()
                    }
                };
                #[cfg(target_arch = "x86_64")]
                let sparse_job = units.sparse.as_ref().map(|s| s.job.clone());
                if tx.send(units).is_ok() {
                    #[cfg(target_arch = "x86_64")]
                    if let (Some(inputs), Some(job)) = (warmup, sparse_job) {
                        inputs.prepare(&job, layout, cancel, _options);
                    }
                }
            })
            .map_err(|error| crate::CodegenError::message(format!("hotspot worker: {error}")))?,
        );
        self.memory.resize_zeroed_within_capacity(image_words);
        self.direct_units = Some(Box::new(Compilation::Pending(rx)));
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::backend) fn prepared_processes(&mut self) -> usize {
        let state = self
            .direct_units
            .as_deref_mut()
            .expect("direct JIT started");
        if let Compilation::Pending(rx) = state {
            *state =
                Compilation::Ready(rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap());
        }
        let Compilation::Ready(units) = state else {
            unreachable!()
        };
        units
            .groups
            .keys()
            .filter(|key| matches!(key, EntryKey::Process(_)))
            .count()
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn staged_calls(&self) -> usize {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units.staged_calls,
            _ => 0,
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn grouped_calls(&self) -> usize {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units.grouped_calls,
            _ => 0,
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn scalar_assertions(&self) -> (usize, usize) {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units
                .processes
                .iter()
                .flatten()
                .filter_map(|entry| entry.assertion.as_ref())
                .fold((0, 0), |(count, masks), a| {
                    (count + 1, masks + usize::from(a.tests_mask()))
                }),
            _ => (0, 0),
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn wait_for_warmup(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        // Setup finishes before the worker receives its first request.
        assert!(
            self.hotspots
                .as_ref()
                .unwrap()
                .plan_direct(EntryKey::Comb, Box::new(move |_, _| tx.send(()).unwrap()))
        );
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn nba_resumptions(&self) -> usize {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units.nba_resumptions,
            _ => 0,
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn scalar_processes(&self) -> usize {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units.scalar_processes,
            _ => 0,
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn scalar_edges(&self) -> usize {
        match self.direct_units.as_deref() {
            Some(Compilation::Ready(units)) => units.scalar_edges,
            _ => 0,
        }
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    pub(in crate::backend) fn skipped_clock_words(&self) -> usize {
        self.direct.as_ref().unwrap().cache.skipped_clock_words()
    }

    #[cfg(test)]
    pub(in crate::backend) fn requested_edge_plans(&self) -> usize {
        let Some(Compilation::Ready(units)) = self.direct_units.as_deref() else {
            return 0;
        };
        units.sparse.as_ref().map_or(0, |state| {
            state
                .requested
                .iter()
                .filter(|key| matches!(key, EntryKey::EvalOnly(_) | EntryKey::EvalApply(_)))
                .count()
        })
    }

    pub(crate) fn direct_schedule(&self) -> Option<&Schedule> {
        if !self.runs_compiled_scheduler() {
            return None;
        }
        let Compilation::Ready(units) = self.direct_units.as_deref()? else {
            return None;
        };
        units.schedule.as_deref()
    }

    pub(in crate::backend::interp) fn direct_needs_services(&self, key: EntryKey) -> bool {
        matches!(self.direct_units.as_deref(),Some(Compilation::Ready(units)) if units.services.contains_key(&key))
    }

    // These entries cannot call services, trigger a halt or end a slot.
    // A report continuation must return to the host in Reactive order.
    // Poll the compiler once for the whole run of immutable entries.
    #[cfg(target_arch = "x86_64")]
    pub(in crate::backend::interp) fn run_group(
        &mut self,
        base: usize,
        mut bits: u64,
    ) -> Exec<u64> {
        let Some(Compilation::Ready(units)) = self.direct_units.as_deref_mut() else {
            return Ok(0);
        };
        let (Some(program), Some(runtime)) = (self.direct.as_mut(), self.hotspots.as_mut()) else {
            return Ok(0);
        };
        let mut ran = 0u64;
        let mut calls = 0;
        while bits != 0 {
            let id = base + bits.trailing_zeros() as usize;
            let Some(Some(entry)) = units.processes.get(id) else {
                break;
            };
            let Some(result) = entry.run_scalar(&mut self.memory, program, id, &mut calls) else {
                break;
            };
            if let Err(error) = result {
                program.cache.invalidate();
                return Err(error);
            }
            ran |= bits.isolate_lowest_one();
            bits &= bits - 1;
        }
        if ran != 0 {
            units.poll_plan(runtime, program.comb_warmup);
            runtime.run_cached_group(self.memory.len_words() * 8, calls);
            #[cfg(test)]
            if ran.count_ones() > 1 {
                units.grouped_calls += ran.count_ones() as usize;
            }
        }
        Ok(ran)
    }

    // Service-free entries have a stable binding after their first run.
    // Keep their steady path out of the compiler and interpreter dispatch
    // frames. Poll both queues at the same safe point as an uncached call.
    #[inline]
    pub(in crate::backend::interp) fn run_cached_process(&mut self, index: usize) -> Option<Exec> {
        let Compilation::Ready(units) = self.direct_units.as_deref_mut()? else {
            return None;
        };
        if units.processes.get(index)?.is_none() {
            return None;
        }
        let program = self.direct.as_mut()?;
        let runtime = self.hotspots.as_mut()?;
        units.poll_plan(runtime, program.comb_warmup);
        let size = self.memory.len_words() * 8;
        let entry = units.processes[index].as_ref().expect("published process");
        #[cfg(target_arch = "x86_64")]
        let step = entry.step(&mut self.memory);
        #[cfg(target_arch = "x86_64")]
        if matches!(step, driver::AssertionStep::Yielded) {
            // Poll the queue even when the shared yield needed no JIT call.
            runtime.run_cached_group(size, 0);
            return Some(Ok(()));
        }
        runtime.run_cached(size);
        program.cache.process(index);
        #[cfg(target_arch = "x86_64")]
        if matches!(step, driver::AssertionStep::Report) {
            let code = entry.code.clone();
            return self.run_direct(|p, backend| p.report_failure(backend, index, &code));
        }
        let result = entry.code.run(self.memory.as_mut_slice());
        if result.is_err() {
            program.cache.invalidate();
        }
        Some(result)
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::backend::interp) fn run_cached_batch(
        &mut self,
        index: usize,
        batch: &mut celox_runtime::timing::NbaBatch<'_>,
    ) -> Option<Exec> {
        let Compilation::Ready(units) = self.direct_units.as_deref_mut()? else {
            return None;
        };
        let entry = units.processes.get(index)?.as_ref()?;
        if !entry.nba_loop || self.layout.trace.is_some() || self.layout.settle.is_some() {
            return None;
        }
        let code = entry.code.clone();
        let program = self.direct.as_mut()?;
        let kernel = &program.kernels[index];
        let (status, delay) = (kernel.status, kernel.delay);
        let size = self.memory.len_words() * 8;
        let runtime = self.hotspots.as_mut()?;
        units.poll_plan(runtime, program.comb_warmup);
        program.cache.process(index);
        let result = loop {
            if let Err(error) = code.run(self.memory.as_mut_slice()) {
                break Err(error);
            }
            match ProcessStatus::from_code(self.get_as(status)) {
                Some(ProcessStatus::Wait) => break Ok(()),
                Some(ProcessStatus::Nba) => {
                    let site = self.get_as::<u64>(delay) as usize;
                    match batch.issue(self, site) {
                        Ok(true) => continue,
                        Ok(false) => break Ok(()),
                        Err(error) => break Err(error),
                    }
                }
                _ => break Err(SimulatorErrorCode::InternalError),
            }
        };
        if result.is_err() {
            self.direct
                .as_mut()
                .expect("bound program")
                .cache
                .invalidate();
        }
        let calls = batch.invocations();
        self.hotspots
            .as_mut()
            .expect("bound runtime")
            .run_cached_group(size, calls);
        #[cfg(test)]
        if let Some(Compilation::Ready(units)) = self.direct_units.as_deref_mut() {
            units.nba_resumptions += (calls - 1) as usize;
        }
        Some(result)
    }

    // The scheduler excludes inter-process wakes and event sources for
    // the entire prefix. Execute blocking writes in order, then let it charge
    // suspensions and enqueue its writes before running another process.
    #[cfg(target_arch = "x86_64")]
    pub(in crate::backend::interp) fn stage_group(
        &mut self,
        base: usize,
        mut bits: u64,
        sites: &mut [u64; 64],
    ) -> Exec<u64> {
        let Some(Compilation::Ready(units)) = self.direct_units.as_deref_mut() else {
            return Ok(0);
        };
        let (Some(program), Some(runtime)) = (self.direct.as_mut(), self.hotspots.as_mut()) else {
            return Ok(0);
        };
        if program.comb_warmup == 0
            || !self.four_state
            || self.layout.trace.is_some()
            || self.layout.settle.is_some()
        {
            return Ok(0);
        }
        let mut ran = 0u64;
        let mut calls = 0;
        while bits != 0 {
            let bit = bits.trailing_zeros() as usize;
            let id = base + bit;
            // Only the individual process path admits a cold entry.
            // An intervening scalar root has no private sites. The
            // scheduler will handle its wait or assertion yield.
            let (result, delay) =
                if let Some(Staged::Ready(code) | Staged::GroupOnly(code)) = units.staged.get(id) {
                    let kernel = &program.kernels[id];
                    if !kernel.at_staged_wait(self.memory.as_slice()) {
                        break;
                    }
                    program.cache.process(id);
                    calls += 1;
                    (code.run(self.memory.as_mut_slice()), Some(kernel.delay))
                } else {
                    let Some(Some(entry)) = units.processes.get(id) else {
                        break;
                    };
                    let Some(result) = entry.run_scalar(&mut self.memory, program, id, &mut calls)
                    else {
                        break;
                    };
                    (result, None)
                };
            sites[bit] = delay.map_or(0, |delay| take_staged_sites(&mut self.memory, delay));
            #[cfg(test)]
            if delay.is_some() {
                units.staged_calls += 1;
            }
            if let Err(error) = result {
                program.cache.invalidate();
                return Err(error);
            }
            ran |= bits.isolate_lowest_one();
            bits &= bits - 1;
        }
        if ran != 0 {
            units.poll_plan(runtime, program.comb_warmup);
            runtime.run_cached_group(self.memory.len_words() * 8, calls);
            #[cfg(test)]
            if ran.count_ones() > 1 {
                units.grouped_calls += ran.count_ones() as usize;
            }
        }
        Ok(ran)
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::backend::interp) fn run_staged_updates(
        &mut self,
        id: usize,
    ) -> Option<Result<u64, SimulatorErrorCode>> {
        let p = self.direct.as_ref()?;
        if p.comb_warmup == 0
            || !self.four_state
            || self.layout.trace.is_some()
            || self.layout.settle.is_some()
        {
            return None;
        }
        let k = p.kernels.get(id)?;
        let delay = k.delay;
        if !k.at_staged_wait(self.memory.as_slice()) {
            return None;
        }
        let Compilation::Ready(units) = self.direct_units.as_deref_mut()? else {
            return None;
        };
        let sparse = units.sparse.as_ref()?;
        let runtime = self.hotspots.as_mut()?;
        let size = self.memory.len_words() * 8;
        if units.staged.len() <= id {
            units.staged.resize_with(id + 1, Staged::default);
        }
        let slot = &mut units.staged[id];
        if matches!(slot, Staged::Cold) {
            *slot = match sparse.warmup.staged.admit(id, runtime, size, || {
                Some([driver::staged(k, &p.signals, &p.observer, size)?])
            }) {
                Some([code])
                    if k.process
                        .actions
                        .iter()
                        .any(|a| matches!(a, Action::Assign(..))) =>
                {
                    Staged::GroupOnly(code)
                }
                Some([code]) => Staged::Ready(code),
                None => Staged::Ineligible,
            };
        }
        // The individual staging hook may only write private samples
        // and NBA operands. Keep the code for a subsequent group call.
        if !matches!(slot, Staged::Ready(_)) {
            return None;
        }
        let p = self.direct.as_mut()?;
        p.cache.process(id);
        units.poll_plan(runtime, p.comb_warmup);
        runtime.run_cached(size);
        #[cfg(test)]
        {
            units.staged_calls += 1;
        }
        let Staged::Ready(code) = &units.staged[id] else {
            unreachable!()
        };
        let result = code.run(self.memory.as_mut_slice());
        if result.is_err() {
            p.cache.invalidate();
        }
        let bits = take_staged_sites(&mut self.memory, delay);
        Some(result.map(|()| bits))
    }

    // Split clock entries retain the same shadows and publisher after
    // admission. Keep subsequent samples out of the compiler dispatch
    // frame, while polling the plan queue at the usual boundary.
    #[inline]
    pub(super) fn sample_direct(&mut self, program: &mut Program, id: usize) -> Option<Exec> {
        if program.domains[id].edge.is_none() {
            return self.dispatch_direct(program, EntryKey::EvalOnly(id));
        }
        let Compilation::Ready(units) = self.direct_units.as_deref_mut()? else {
            return None;
        };
        units.poll_plan(self.hotspots.as_mut()?, program.comb_warmup);
        self.run_bound_sample(program, id)
    }

    #[inline]
    fn run_bound_sample(&mut self, program: &mut Program, id: usize) -> Option<Exec> {
        let runtime = self.hotspots.as_mut()?;
        let domain = &mut program.domains[id];
        let edge = domain.edge.as_ref()?;
        debug_assert!(self.emit_triggers);
        #[cfg(target_arch = "x86_64")]
        let active = !edge.masked
            || program
                .cache
                .sample_mask(id, &mut self.memory, !domain.superseded.is_empty());
        #[cfg(not(target_arch = "x86_64"))]
        let active = true;
        // Even an idle sample needs its publisher. A write between
        // phases can require restoring the previously sampled value.
        let result = if active {
            runtime.run_cached(self.memory.len_words() * 8);
            edge.sample.run(self.memory.as_mut_slice())
        } else {
            Ok(())
        };
        if result.is_ok() {
            domain.sampled = ClockSample::Native;
        }
        Some(result)
    }

    pub(in crate::backend::interp) fn dispatch_direct(
        &mut self,
        program: &mut Program,
        key: EntryKey,
    ) -> Option<Exec> {
        let state = self.direct_units.as_deref_mut()?;
        let runtime = self.hotspots.as_mut()?;
        if let Compilation::Pending(rx) = state {
            let Ok(units) = rx.try_recv() else {
                #[cfg(target_arch = "x86_64")]
                return program
                    .transitions
                    .as_mut()?
                    .run(key, runtime, &mut self.memory);
                #[cfg(not(target_arch = "x86_64"))]
                return None;
            };
            if units.sparse.is_some() {
                runtime.track_drivers(program.comb.len());
            }
            *state = Compilation::Ready(units);
        }
        let Compilation::Ready(units) = state else {
            unreachable!()
        };
        units.poll_plan(runtime, program.comb_warmup);
        let size = self.memory.len_words() * 8;
        #[cfg(target_arch = "x86_64")]
        let mut assertion = None;
        #[cfg(target_arch = "x86_64")]
        if let EntryKey::Process(id) = key
            && program.comb_warmup != 0
            && self.four_state
            && self.layout.trace.is_none()
            && self.layout.settle.is_none()
            && let Some(sparse) = units.sparse.as_mut()
            && !sparse.requested.contains(&key)
            && sparse.tried_scalar.insert(key)
            && let Some([code]) = sparse.warmup.processes.admit(id, runtime, size, || {
                Some([driver::process(
                    program.kernels.get(id)?,
                    &program.signals,
                    &program.observer,
                    size,
                )
                .or_else(|| {
                    let (code, state) = driver::assertion(program, id, size)?;
                    assertion = Some(state);
                    Some(code)
                })?])
            })
        {
            if units.processes.len() <= id {
                units.processes.resize_with(id + 1, || None);
            }
            // A prepared loop can yield the same NBA site several times.
            // Only the scheduler's ordered queue may batch those returns.
            let nba_loop = program.kernels[id].nba_loop();
            let entry = ProcessEntry {
                nba_loop,
                scalar: !nba_loop,
                code: code.clone(),
                assertion,
            };
            let step = entry.step(&mut self.memory);
            units.processes[id] = Some(entry);
            #[cfg(test)]
            {
                units.scalar_processes += usize::from(!nba_loop);
            }
            runtime.run_cached_group(
                size,
                u64::from(!matches!(step, driver::AssertionStep::Yielded)),
            );
            match step {
                driver::AssertionStep::Report => {
                    return Some(program.report_failure(self, id, &code));
                }
                driver::AssertionStep::Yielded => return Some(Ok(())),
                driver::AssertionStep::Run => {}
            }
            return Some(code.run(self.memory.as_mut_slice()));
        }
        #[cfg(target_arch = "x86_64")]
        if let EntryKey::EvalOnly(id) = key
            && program.domains[id].edge.is_none()
            && program.comb_warmup != 0
            && self.emit_triggers
            && self.layout.trace.is_none()
            && self.layout.settle.is_none()
            && let Some(sparse) = units.sparse.as_mut()
            && !sparse.requested.contains(&key)
            && sparse.tried_scalar.insert(key)
            && let Some(slots) = sparse.job.source.shadows.get(id)
            && let Some([sample, publish]) = sparse.warmup.edges.admit(id, runtime, size, || {
                driver::edge(
                    &program.signals,
                    &program.observer,
                    &program.domains[id].body,
                    program.cache.masks(id),
                    slots,
                    &self.layout,
                    size,
                )
            })
        {
            program.domains[id].edge = Some(Box::new(Edge {
                masked: !program.cache.masks(id).is_empty(),
                sample,
                publish,
                slots: Arc::new(slots.clone()),
            }));
            sparse.requested.insert(key);
            #[cfg(test)]
            {
                units.scalar_edges += 1;
            }
        }
        if let EntryKey::EvalOnly(id) = key
            && program.domains[id].edge.is_none()
            && let Some(slots) = units.paired.get(&id)
        {
            // Never sample into shadows until their publisher is available.
            let [sample, publish] = match runtime.prepare_edge(id, size) {
                Ok(pair) => pair,
                Err(missing) => {
                    units.submit(missing, runtime);
                    return None;
                }
            };
            program.domains[id].edge = Some(Box::new(Edge {
                #[cfg(target_arch = "x86_64")]
                masked: false,
                sample: sample.clone(),
                publish: publish.clone(),
                slots: slots.clone(),
            }));
        }
        if let EntryKey::EvalOnly(id) = key
            && program.domains[id].edge.is_some()
        {
            return self.run_bound_sample(program, id);
        }
        if let Some(code) = runtime.prepare(key, size) {
            if let Some(services) = units.services.get(&key) {
                let services = services.clone();
                let code = code.clone();
                return Some(services.run(key, &code, program, self));
            }
            // Only ordinary process entries have a permanent binding.
            // The scheduler occupies the next ordinal and can be replaced
            // by an optimized image between two runs.
            if let EntryKey::Process(id) = key
                && id < program.kernels.len()
            {
                if units.processes.len() <= id {
                    units.processes.resize_with(id + 1, || None);
                }
                units.processes[id] = Some(ProcessEntry {
                    #[cfg(target_arch = "x86_64")]
                    nba_loop: program.kernels.get(id).is_some_and(Kernel::nba_loop),
                    #[cfg(target_arch = "x86_64")]
                    scalar: false,
                    code: code.clone(),
                    #[cfg(target_arch = "x86_64")]
                    assertion: None,
                });
            }
            return Some(code.run(self.memory.as_mut_slice()));
        }
        if key == EntryKey::Comb && program.comb_warmup != 0 {
            runtime.note_direct_interpretation();
            return None;
        }
        #[cfg(target_arch = "x86_64")]
        if let Some(transitions) = &mut program.transitions
            && let Some(result) = transitions.run(key, runtime, &mut self.memory)
        {
            // A complete native pair covers this request. Do not queue
            // another standalone copy ahead of the scheduler.
            return Some(result);
        }
        units.request(key, runtime);
        units.submit(key, runtime);
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn logical_windows_partition_only_at_unpacked_element_boundaries() {
        for lane in [1usize, 2, 3, 7, 8, 33, 65, 127, 295] {
            for start in [0, 1, lane - 1, lane, lane + 1, 2 * lane - 1] {
                for w in [1, 2, lane, lane + 1, 2 * lane + 1] {
                    let ranges = super::element_parts(start, w, lane);
                    let mut expected = Vec::new();
                    let end = start + w;
                    let mut at = start;
                    while at < end {
                        let n = (end - at).min(lane - at % lane);
                        expected.push((at, n));
                        at += n;
                    }
                    assert_eq!(ranges.len(), expected.len());
                    assert!(ranges.clone().eq(expected.iter().copied()));
                    assert!(ranges.rev().eq(expected.into_iter().rev()));
                }
            }
        }
    }

    #[test]
    fn scheduled_inputs_move_to_unused_entries_without_reallocating() {
        use super::{AbsoluteAddr, DirectGroup, EntryKey, SirProgram, Units, UpdateEntry};
        use celox_sir::{SIRBuilder, SIRInstruction, SIRValue};
        let mut builder = SIRBuilder::new();
        let dst = builder.alloc_bit(8, false);
        builder.emit(SIRInstruction::Imm(dst, SIRValue::new(42u8)));
        let unit = builder.flush_eu().unwrap();
        let signal = AbsoluteAddr {
            instance_id: celox_design::InstanceId(0),
            var_id: celox_design::StateObjectId(1),
        };
        let mut inputs = SirProgram {
            updates: Default::default(),
            processes: Vec::new(),
            functions: Vec::new(),
            parallel: None,
        };
        inputs.updates.observe = vec![unit.clone()];
        let observe = inputs.updates.observe.as_ptr();
        let mut units = Units::default();
        units.groups.insert(EntryKey::Comb, DirectGroup::Observe);
        let sample = vec![unit.clone(), unit.clone()];
        let sample_ptr = sample.as_ptr();
        let event = inputs.updates.events.entry(signal).or_default();
        event.set(UpdateEntry::Sample, sample);
        event.set(UpdateEntry::Publish, vec![unit.clone()]);
        let publish = event.entry(UpdateEntry::Publish).unwrap().as_ptr();
        units.groups.insert(
            EntryKey::EvalOnly(0),
            DirectGroup::Event(signal, UpdateEntry::Sample),
        );
        units.groups.insert(
            EntryKey::Apply(0),
            DirectGroup::Event(signal, UpdateEntry::Publish),
        );
        let instructions =
            |unit: &super::Unit| unit.blocks[&unit.entry_block_id].instructions.as_ptr();
        let process = instructions(&unit);
        inputs.processes = vec![unit.clone(), unit];
        units
            .groups
            .insert(EntryKey::Process(0), DirectGroup::Process(0));
        units
            .groups
            .insert(EntryKey::Process(1), DirectGroup::Process(1));
        // A demanded standalone group remains independent of a worker
        // that could still be reading the same input.
        let copy = units
            .groups
            .remove(&EntryKey::Apply(0))
            .unwrap()
            .materialize(Some(&inputs));
        assert_eq!(copy.len(), 1);
        assert_ne!(copy.as_ptr(), publish);
        let copy = units
            .groups
            .remove(&EntryKey::Process(0))
            .unwrap()
            .materialize(Some(&inputs));
        assert_ne!(instructions(&copy[0]), instructions(&inputs.processes[0]));
        units.detach_groups(&mut inputs);
        assert!(inputs.processes.is_empty());
        assert!(!units.groups.contains_key(&EntryKey::Process(0)));
        assert!(inputs.updates.observe.is_empty());
        assert!(inputs.updates.at(&signal, UpdateEntry::Sample).is_none());
        assert_eq!(
            inputs
                .updates
                .at(&signal, UpdateEntry::Publish)
                .unwrap()
                .as_ptr(),
            publish
        );
        let mut take = |key| units.groups.remove(&key).unwrap().materialize(None);
        let moved_observe = take(EntryKey::Comb);
        assert_eq!(moved_observe.as_ptr(), observe);
        let moved_sample = take(EntryKey::EvalOnly(0));
        assert_eq!(moved_sample.as_ptr(), sample_ptr);
        assert_eq!(instructions(&take(EntryKey::Process(1))[0]), process);
    }

    use super::{account_comb_pass, comb_warmup};

    #[test]
    fn feedback_budget_reserves_each_plane_comparison_and_the_loop_tail() {
        use super::{MAX_EXPR_INSTRUCTIONS as LIMIT, feedback_fits};
        assert!(feedback_fits(19_000, 276));
        assert!(feedback_fits(LIMIT - 3 * 512 - 3, 512));
        assert!(!feedback_fits(LIMIT - 3 * 512 - 2, 512));
        assert!(!feedback_fits(LIMIT + 1, 1));
        assert!(!feedback_fits(usize::MAX, 512));
    }
    #[test]
    fn copy_probe_budget_accounts_for_earlier_drivers_and_conversions() {
        use super::{MAX_EXPR_INSTRUCTIONS as LIMIT, copy_fits};
        for (convert, cost) in [(false, 2), (true, 3)] {
            let lanes = 8192;
            let prefix = LIMIT - cost * lanes;
            assert!(copy_fits(0, lanes, convert));
            assert!(copy_fits(prefix, lanes, convert));
            assert!(!copy_fits(prefix + 1, lanes, convert));
            assert!(!copy_fits(0, usize::MAX, convert));
        }
    }

    #[test]
    fn only_large_driver_groups_wait_for_sustained_work() {
        assert_eq!(comb_warmup(4095), 0);
        assert_eq!(comb_warmup(4096), 4096 * 2048);
    }

    #[test]
    fn isolated_bursts_do_not_replace_sparse_comb_but_sustained_work_can() {
        let initial = comb_warmup(4097);
        let mut remaining = initial;
        for _ in 0..3000 {
            account_comb_pass(&mut remaining, 4097, 4097);
            for _ in 0..16 {
                account_comb_pass(&mut remaining, 4097, 0);
            }
        }
        assert_eq!(remaining, initial);
        account_comb_pass(&mut remaining, 4097, 257);
        assert_eq!(remaining, initial);
        account_comb_pass(&mut remaining, 4097, 258);
        assert_eq!(remaining, initial - 1);
        for _ in 0..2200 {
            account_comb_pass(&mut remaining, 4097, 4097);
        }
        assert_eq!(remaining, 0);
        account_comb_pass(&mut remaining, 4097, 0);
        assert_eq!(remaining, 0);
    }
}
