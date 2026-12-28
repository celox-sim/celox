//! Preserve intermediate changes of watched signals without returning to
//! the scheduler between blocking statements. Sensitivity snapshots and
//! occurrence counters live in the image and survive checkpoint restores.

use std::collections::BTreeSet;

use celox_design::{CounterKind, EVENT_COUNTER_WIDTH, EventWatch};
use celox_frontend_core::direct::Request;
use celox_runtime::timing::{CountedRefs, GateCounterRefs, GatedWriteRefs, Value};

use super::*;

/// A saved input slice has its own occurrence count. It can change
/// twice before the testbench requests combinational evaluation.
#[derive(Clone)]
pub(super) struct SliceCounter<A> {
    pub(super) lsb: usize,
    pub(super) width: usize,
    pub(super) counter: A,
}

#[derive(Clone)]
pub(super) struct Sensitivity<A> {
    pub(super) ran: A,
    // Source signal, least significant bit and saved input range.
    pub(super) inputs: Vec<(A, usize, A)>,
}

#[derive(Default)]
pub(super) struct Declaration {
    gated: Vec<(usize, CounterKind, celox_design::WaitGate<AbsoluteAddr>)>,
    pub(super) sensitivity: HashMap<usize, Sensitivity<AbsoluteAddr>>,
    pub(super) counters: Vec<(usize, EventWatch<AbsoluteAddr>)>,
    pub(super) slices: HashMap<usize, Vec<SliceCounter<AbsoluteAddr>>>,
}

pub(super) struct Observer {
    // Most destinations need no occurrence tracking. Keep the hot negative
    // lookup independent of the number and kind of registered probes.
    observed: Vec<bool>,
    gated: HashMap<usize, Vec<GatedWriteRefs>>,
    sensitivity: HashMap<usize, Sensitivity<SignalSlot>>,
    counters: HashMap<usize, CountedRefs>,
    slices: HashMap<usize, Vec<SliceCounter<SignalSlot>>>,
}

// A host read or declaration initializer can settle continuous drivers
// before timed level controls arm. Record whether this first settle has
// happened in the image so a checkpoint on either side can restore it.
pub(super) struct InitialWaits<A> {
    pub(super) settled: A,
    terms: Vec<(usize, usize)>,
    inputs: HashMap<usize, Vec<(A, A)>>,
}

pub(super) fn initial_waits(
    processes: &[Process],
    addresses: &[AbsoluteAddr],
    design: &mut RuntimeDesign,
    schema: &mut RuntimeSchema<AbsoluteAddr>,
) -> Option<InitialWaits<AbsoluteAddr>> {
    let mut terms = Vec::new();
    let mut copies = HashMap::default();
    let mut inputs = HashMap::<_, Vec<_>>::default();
    for (id, p) in processes.iter().enumerate() {
        if !p.repeats
            || p.program.is_some()
            || p.frame.is_some()
            || p.deadline.is_some()
            || p.assertion
            || p.kind != celox_design::ProcessKind::Regular
        {
            continue;
        }
        // Only baseline samples can precede the event control. The body
        // will take the next samples when it loops back to that control.
        let first = p
            .actions
            .iter()
            .find(|a| !matches!(a, Action::Sample(_, e) if comb_cache::pure(e)));
        if !matches!(first, Some(Action::Wait(0))) {
            continue;
        }
        for &(input, kind) in &p.waits[0] {
            if kind != CounterKind::Changes {
                continue;
            }
            let signal = addresses[input];
            if schema.comb_writes.contains(&signal) {
                terms.push((id, input));
            } else if signal.instance_id == InstanceId(0)
                && let Some(var) = design.variable(&signal)
                && var.var_kind == celox_frontend_core::VariableKind::Input
            {
                // Snapshot only watched host inputs, once per source signal.
                // The normal initial copy pass runs after static declarations
                // and before the first external drive, even on a timed build.
                let width = design.state_objects[&signal].width;
                let copy = *copies.entry(signal).or_insert_with(|| {
                    let copy = if design.state_objects[&signal].is_4state {
                        design.allocate_testbench_logic_slot(width)
                    } else {
                        design.allocate_testbench_slot(width, false)
                    };
                    schema.initial_copies.push((signal, copy));
                    copy
                });
                inputs.entry(id).or_default().push((signal, copy));
            }
        }
    }
    (!terms.is_empty() || !inputs.is_empty()).then(|| InitialWaits {
        settled: design.allocate_testbench_slot(1, false),
        terms,
        inputs,
    })
}

impl InitialWaits<AbsoluteAddr> {
    pub(super) fn resolve(self, backend: &InterpBackend) -> InitialWaits<SignalSlot> {
        InitialWaits {
            settled: backend.resolve_signal(&self.settled),
            terms: self.terms,
            inputs: self
                .inputs
                .into_iter()
                .map(|(id, pairs)| {
                    let pairs = pairs
                        .into_iter()
                        .map(|(input, copy)| {
                            (
                                backend.resolve_signal(&input),
                                backend.resolve_signal(&copy),
                            )
                        })
                        .collect();
                    (id, pairs)
                })
                .collect(),
        }
    }
}

impl InitialWaits<SignalSlot> {
    // The initial active queue can run before the first settle. A drive
    // after construction must also wake a control that has not run yet.
    #[cold]
    pub(super) fn enter(&self, backend: &mut InterpBackend, index: usize, resume: SignalSlot) {
        if let Some(inputs) = self.inputs.get(&index)
            && inputs.iter().any(|&(input, copy)| {
                !Observer::input_matches(backend, input, 0, copy).unwrap_or_else(|| {
                    backend.get_four_state(input) == backend.get_four_state(copy)
                })
            })
        {
            backend.set(resume, 1u32);
        }
    }
}

// An undriven Z and an initial all-X drive both lack a resolved bit.
// Keep partially known baselines so a change to any other bit still
// counts. Later events use the normal X/Z counters.
fn initial_value(backend: &InterpBackend, signal: SignalSlot) -> Option<SampledValue> {
    #[cfg(target_endian = "little")]
    if let Some((bits, mask)) = read_lane(backend, signal, 0, signal.width) {
        return (mask != narrow_mask(signal.width)).then_some(SampledValue::Word(bits, mask));
    }
    let (bits, mask) = backend.get_four_state(signal);
    (mask != low_mask(signal.width))
        .then(|| SampledValue::Wide(SIRValue::new_four_state(bits, mask)))
}

impl Program {
    #[cold]
    pub(super) fn first_settle(&mut self, backend: &mut InterpBackend) -> Exec {
        let waits = self.initial_waits.as_ref().unwrap();
        let settled = waits.settled;
        let mut pending = Vec::with_capacity(waits.terms.len());
        for terms in waits.terms.chunk_by(|a, b| a.0 == b.0) {
            let kernel = &self.kernels[terms[0].0];
            if backend.get_as::<u32>(kernel.resume) != 0 {
                continue;
            }
            // A selection or other expression waits on a synthetic signal.
            // Arm it against the declaration values, just as the process
            // would do on entry. Initializing the slot is not an event.
            let mut eval = self.process_eval(backend, kernel);
            for action in &kernel.process.actions {
                let Action::Sample(i, expr) = action else {
                    break;
                };
                let value = eval.expr(expr)?;
                eval.store_signal(eval.signals[*i], value);
            }
            for &(id, i) in terms {
                pending.push((id, i, initial_value(backend, self.signals[i])));
            }
        }
        self.settle(backend)?;
        for (id, i, baseline) in pending {
            if initial_value(backend, self.signals[i]) != baseline {
                // The first continuation enters the body following Wait(0).
                // The scheduler still runs it once in normal active order.
                backend.set(self.kernels[id].resume, 1u32);
            }
        }
        backend.set(settled, 1u8);
        Ok(())
    }
}

pub(super) fn declare(
    comb: &[Stmt],
    domains: &[Domain],
    processes: &[Process],
    watched: &[bool],
    addresses: &[AbsoluteAddr],
    design: &mut RuntimeDesign,
    schema: &mut RuntimeSchema<AbsoluteAddr>,
) -> Declaration {
    let mut declaration = Declaration::default();
    // A portable SV frame includes counters for pulses within one
    // activation even when no wait in this process samples that signal.
    let mut pulses = BTreeSet::new();
    // Deadline-driven procedures can run consecutive iterations
    // without suspending. Keep counters for their full set of writes,
    // including the driven value that other processes can observe.
    for p in processes.iter().filter(|p| p.deadline.is_some()) {
        for action in &p.actions {
            if let Action::Assign(i, _) = action {
                pulses.insert(*i);
            }
        }
    }
    for process in processes.iter().filter(|p| p.frame.is_some()) {
        let mut written = BTreeSet::new();
        for action in &process.actions {
            match action {
                Action::Assign(i, _) if !written.insert(*i) => {
                    if design.state_objects[&addresses[*i]].array_dims.is_empty() {
                        pulses.insert(*i);
                    }
                }
                Action::IfFalse(..) | Action::Assign(..) | Action::Execute(..) => {}
                _ => written.clear(),
            }
        }
    }
    if pulses.is_empty()
        && !watched.contains(&true)
        && !comb.iter().any(|stmt| matches!(stmt, Stmt::OnChange(..)))
    {
        return declaration;
    }

    for (site, terms) in schema
        .wait_sites
        .iter()
        .zip(processes.iter().flat_map(|p| &p.waits))
    {
        for (gate, &(i, kind)) in site.gates.iter().zip(terms) {
            if let Some(gate) = gate
                && gate.counters.is_some()
            {
                declaration.gated.push((i, kind, *gate));
            }
        }
    }
    let mut counted = pulses.clone();
    // Unlike waits, monitors sample an occurrence counter at slot end.
    // They need it even for a single write between suspension points.
    for request in processes
        .iter()
        .filter_map(|p| p.frame.as_ref())
        .flat_map(|f| &f.requests)
    {
        if request.kind == celox_design::HostRequestKind::FileIo
            && matches!(request.operation, 17 | 18)
        {
            // The first argument of $fmonitor is its captured descriptor.
            counted.extend(
                request
                    .args
                    .iter()
                    .skip(usize::from(request.operation == 18))
                    .map(|arg| arg.id),
            );
        }
    }
    // An ordinary process output can drive a clock through combinational
    // logic without being an event source itself. Record these edges at
    // the store so an inactive-region continuation cannot hide them.
    if !processes.is_empty() {
        // A clock derived from an FF output must pass the scheduler's
        // stable-edge check after the source domain publishes. Counting
        // each combinational store bypasses that check across $stop.
        let derived: BTreeSet<_> = design
            .events
            .derived_events
            .values()
            .flatten()
            .copied()
            .collect();
        for (i, addr) in addresses.iter().enumerate() {
            if watched[i] && schema.comb_writes.contains(addr) && !derived.contains(addr) {
                counted.insert(i);
            }
        }
    }
    let mut monitored = BTreeSet::new();
    for stmt in comb {
        if let Stmt::OnChange(terms, _, Some(_)) = stmt {
            monitored.extend(terms.iter().map(|&(i, _, _)| i));
        }
    }
    for (index, stmt) in comb.iter().enumerate() {
        if matches!(stmt, Stmt::Assign(..) | Stmt::Store(..)) {
            continue;
        }
        let mut writes = BTreeSet::new();
        let mut sensitive = false;
        stmt.visit(&mut |_| {}, &mut |i| {
            if !writes.insert(i) && (watched[i] || monitored.contains(&i)) {
                counted.insert(i);
                sensitive = true;
            }
        });
        let mut reads = BTreeSet::new();
        if let Stmt::OnChange(terms, _, Some(base)) = stmt {
            let mut inputs = Vec::with_capacity(2 * terms.len());
            for (n, &(i, lsb, width)) in terms.iter().enumerate() {
                let saved = base + 1 + n * 3;
                declaration.slices.entry(i).or_default().push(SliceCounter {
                    lsb,
                    width,
                    counter: addresses[saved + 1],
                });
                inputs.push((addresses[i], lsb, addresses[saved]));
                inputs.push((addresses[saved + 1], 0, addresses[saved + 2]));
            }
            declaration.sensitivity.insert(
                index,
                Sensitivity {
                    ran: addresses[*base],
                    inputs,
                },
            );
            continue;
        }
        if let Stmt::OnChange(terms, _, None) = stmt {
            reads.extend(terms.iter().copied());
        } else if sensitive {
            // Repeating a default-then-override assignment on every settle
            // would invent a pulse even when its inputs did not change.
            inputs(stmt, &mut reads);
            reads.retain(|(i, _, _)| !writes.contains(i));
        } else {
            continue;
        }
        let track_pulses = matches!(stmt, Stmt::OnChange(_, _, None)) && !processes.is_empty();
        let mut inputs = Vec::new();
        for (i, lsb, width) in reads {
            let signal = addresses[i];
            let copy = if design.state_objects[&signal].is_4state {
                design.allocate_testbench_logic_slot(width)
            } else {
                design.allocate_testbench_slot(width, false)
            };
            inputs.push((signal, lsb, copy));
            if track_pulses {
                let counter = design.allocate_testbench_slot(EVENT_COUNTER_WIDTH, false);
                let seen = design.allocate_testbench_slot(EVENT_COUNTER_WIDTH, false);
                declaration.slices.entry(i).or_default().push(SliceCounter {
                    lsb,
                    width,
                    counter,
                });
                inputs.push((counter, 0, seen));
            }
        }
        declaration.sensitivity.insert(
            index,
            Sensitivity {
                ran: design.allocate_testbench_slot(1, false),
                inputs,
            },
        );
    }

    // NBA publication can change a watched bit twice before control
    // returns to the scheduler, even in a single clocked process.
    for domain in domains {
        let mut seen = BTreeSet::new();
        for stmt in domain.body.iter() {
            stmt.visit(&mut |_| {}, &mut |i| {
                if watched[i] && !seen.insert(i) {
                    counted.insert(i);
                }
            });
        }
    }
    for process in processes {
        process_candidates(process, watched, &mut counted);
    }
    // Automatic locals are cells shared only by related activations.
    // A global write counter would count changes in unrelated children.
    for frame in processes.iter().filter_map(|p| p.frame.as_ref()) {
        for (id, _) in &frame.locals {
            counted.remove(id);
        }
    }
    if counted.is_empty() {
        return declaration;
    }
    // Each wait contributes its resolved addresses once. Looking up
    // the three transition kinds must not scan every site for every
    // observed signal, including aliases of another process's inputs.
    let waits: crate::HashSet<_> = schema
        .wait_sites
        .iter()
        .flat_map(|site| site.terms.iter().copied())
        .collect();
    let kinds = design.event_kinds();
    for i in counted {
        let signal = addresses[i];
        let width = design.state_objects[&signal].width;
        let four_state = design.state_objects[&signal].is_4state;
        let canonical = design.events.canonical(signal);
        let mut domains: Vec<_> = kinds
            .get(&canonical)
            .map(|&kind| (canonical, CounterKind::for_domain(kind)))
            .into_iter()
            .collect();
        for sibling in design.events.same_signal_siblings(canonical) {
            if let Some(&kind) = kinds.get(&sibling) {
                let entry = (sibling, CounterKind::for_domain(kind));
                if !domains.contains(&entry) {
                    domains.push(entry);
                }
            }
        }
        let mut counter = |kind| {
            if pulses.contains(&i) {
                let id = design.allocate_testbench_slot(EVENT_COUNTER_WIDTH, false);
                let field = match kind {
                    CounterKind::Changes => "changes",
                    CounterKind::Rises => "rises",
                    CounterKind::Falls => "falls",
                };
                design.name_frame_slot(
                    id,
                    format!("$counter[{}].{field}", design.get_path(&signal)),
                );
                return Some(id);
            }
            (!domains.is_empty() || waits.contains(&(signal, kind)))
                .then(|| design.allocate_testbench_slot(EVENT_COUNTER_WIDTH, false))
        };
        let watch = EventWatch {
            signal,
            width,
            four_state,
            changes: counter(CounterKind::Changes),
            rises: counter(CounterKind::Rises),
            falls: counter(CounterKind::Falls),
            domains,
        };
        // Unobserved pulses own storage, but have no scheduler baseline.
        if watched[i] {
            schema.watches.push(watch.clone());
        }
        declaration.counters.push((i, watch));
    }
    declaration
}

/// A later write in a process, or another iteration of a loop, can undo
/// a signal before the scheduler observes it. An unconditional suspension
/// ends a straight-line run of assignments.
fn process_candidates(process: &Process, watched: &[bool], counted: &mut BTreeSet<usize>) {
    let mut seen = BTreeSet::new();
    let mut earlier = BTreeSet::new();
    let mut skip_to = 0;
    let mut first = 0;
    for (pc, action) in process.actions.iter().enumerate() {
        let mut write = |i: usize| {
            if watched[i] && !seen.insert(i) {
                counted.insert(i);
            }
        };
        match action {
            Action::Assign(i, _) => write(*i),
            Action::Execute(stmt) | Action::ForceStore(stmt) => stmt.visit(&mut |_| {}, &mut write),
            Action::Jump(to) if *to <= pc => {
                if *to >= first {
                    counted.extend(seen.iter().copied());
                } else {
                    // The tail of one iteration and the head of the next
                    // execute without a scheduler check between them.
                    counted.extend(seen.intersection(&earlier).copied());
                }
            }
            Action::IfFalse(_, to) | Action::Jump(to) => skip_to = skip_to.max(*to),
            // The cycle host also suspends across nonzero clock waits.
            // Counting writes on opposite sides as a single pulse can
            // merge an asynchronous edge into the following clock batch.
            Action::Delay(_)
            | Action::Pause(..)
            | Action::Wait(_)
            | Action::LevelWait(_)
            | Action::Pending(_)
            | Action::Nonblocking(..)
            | Action::Testbench(
                Request::Next {
                    cycles: celox_testbench::ClockCount::Static(1..),
                    ..
                }
                | Request::Reset { .. },
            ) if pc >= skip_to => {
                earlier.append(&mut seen);
                first = pc + 1;
            }
            _ => {}
        }
    }
    if process.repeats {
        if first == 0 {
            counted.extend(seen);
        } else {
            counted.extend(seen.intersection(&earlier).copied());
        }
    }
}

type Reads = BTreeSet<(usize, usize, usize)>;

fn inputs(stmt: &Stmt, reads: &mut Reads) {
    match stmt {
        Stmt::Assign(_, rhs) => expression_inputs(rhs, reads),
        Stmt::Store(_, offset, _, rhs) => {
            expression_inputs(offset, reads);
            expression_inputs(rhs, reads);
        }
        Stmt::If(cond, a, b) => {
            expression_inputs(cond, reads);
            for stmt in a.iter().chain(b) {
                inputs(stmt, reads);
            }
        }
        Stmt::For(spec) => {
            expression_inputs(&spec.start, reads);
            expression_inputs(&spec.end, reads);
            for stmt in &spec.body {
                inputs(stmt, reads);
            }
        }
        Stmt::Emit(_, args) => args.iter().for_each(|expr| expression_inputs(expr, reads)),
        Stmt::Eval(e) => expression_inputs(e, reads),
        Stmt::Continue | Stmt::Disable(_) | Stmt::Break => {}
        Stmt::Loop {
            test, body, step, ..
        } => {
            use celox_frontend_core::direct::LoopTest;
            match test.as_ref() {
                LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                    expression_inputs(e, reads)
                }
                LoopTest::Always => {}
            }
            for stmt in body.iter().chain(step) {
                inputs(stmt, reads);
            }
        }
        Stmt::Blocking(stmt) | Stmt::Active(stmt) | Stmt::CopyOut(stmt) => inputs(stmt, reads),
        Stmt::Named(_, _, body)
        | Stmt::RandomStream { body, .. }
        | Stmt::OnChange(_, body, _)
        | Stmt::Block(body)
        | Stmt::Call(body)
        | Stmt::Parallel(body) => {
            for stmt in body {
                inputs(stmt, reads);
            }
        }
    }
}

fn expression_inputs(expr: &Expr, reads: &mut Reads) {
    match &expr.op {
        Op::Read(i) => {
            reads.insert((*i, 0, expr.width));
        }
        Op::Select(base, lsb) => {
            if let Op::Read(i) = base.op {
                reads.insert((i, *lsb, expr.width));
            } else {
                expression_inputs(base, reads);
            }
        }
        Op::Unary(_, a)
        | Op::Index(_, a)
        | Op::ElementOffset(a, ..)
        | Op::Window(a, ..)
        | Op::RealCount(a) => expression_inputs(a, reads),
        Op::Binary(_, a, b)
        | Op::Checked(_, a, b)
        | Op::StringCompare(_, a, b)
        | Op::Power(a, b)
        | Op::Slice(a, b) => {
            expression_inputs(a, reads);
            expression_inputs(b, reads);
        }
        Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
            expression_inputs(c, reads);
            expression_inputs(a, reads);
            expression_inputs(b, reads);
        }
        Op::Array(call) => {
            let mut inputs = Reads::default();
            for expr in call.expressions() {
                expression_inputs(expr, &mut inputs);
            }
            reads.extend(
                inputs
                    .into_iter()
                    .filter(|(i, ..)| !call.locals().any(|slot| slot == *i)),
            );
        }
        Op::Invoke(call) => call.inputs().for_each(|e| expression_inputs(e, reads)),
        Op::Channel {
            endpoints: parts, ..
        }
        | Op::Gather(_, parts)
        | Op::Lookup(parts)
        | Op::Object(_, parts)
        | Op::Container(_, _, parts)
        | Op::Resolve(_, parts)
        | Op::TimeFormat(_, parts)
        | Op::ReadSequence(_, parts)
        | Op::ReadMemory(_, parts)
        | Op::StringMethod(_, parts)
        | Op::CountBits(parts)
        | Op::Concat(parts) => {
            for part in parts {
                expression_inputs(part, reads);
            }
        }
        Op::Error(_) | Op::String(..) | Op::Const(..) | Op::Time(_) => {}
    }
}

impl Declaration {
    pub(super) fn resolve(self, backend: &InterpBackend, signals: &[SignalSlot]) -> Observer {
        let signal = |addr| backend.resolve_signal(&addr);
        let sensitivity = self
            .sensitivity
            .into_iter()
            .map(|(index, gate)| {
                (
                    index,
                    Sensitivity {
                        ran: signal(gate.ran),
                        inputs: gate
                            .inputs
                            .into_iter()
                            .map(|(input, lsb, copy)| (signal(input), lsb, signal(copy)))
                            .collect(),
                    },
                )
            })
            .collect();
        let counters: HashMap<_, _> = self
            .counters
            .into_iter()
            .map(|(index, watch)| {
                (
                    index,
                    CountedRefs {
                        signal: signal(watch.signal),
                        changes: watch.changes.map(signal),
                        rises: watch.rises.map(signal),
                        falls: watch.falls.map(signal),
                    },
                )
            })
            .collect();
        let slices: HashMap<_, _> = self
            .slices
            .into_iter()
            .map(|(i, entries)| {
                (
                    i,
                    entries
                        .into_iter()
                        .map(|entry| SliceCounter {
                            lsb: entry.lsb,
                            width: entry.width,
                            counter: signal(entry.counter),
                        })
                        .collect(),
                )
            })
            .collect();
        let mut gated = HashMap::<usize, Vec<GatedWriteRefs>>::default();
        for (i, kind, gate) in self.gated {
            let counters = gate.counters.expect("counted gate");
            gated.entry(i).or_default().push(GatedWriteRefs {
                signal: signals[i],
                kind,
                gate: signal(gate.signal),
                counters: GateCounterRefs {
                    gated: signal(counters.gated),
                    all: signal(counters.all),
                },
            });
        }
        let mut observed = vec![false; signals.len()];
        for &i in counters.keys().chain(slices.keys()).chain(gated.keys()) {
            observed[i] = true;
        }
        Observer {
            observed,
            gated,
            slices,
            sensitivity,
            counters,
        }
    }
}

impl Observer {
    #[cfg(all(test, target_endian = "little"))]
    pub(super) fn for_counter(counter: Option<CountedRefs>) -> Self {
        Self {
            observed: vec![counter.is_some(), false],
            gated: HashMap::default(),
            sensitivity: HashMap::default(),
            counters: counter.into_iter().map(|c| (0, c)).collect(),
            slices: HashMap::default(),
        }
    }

    // Check without consuming the inputs of a procedure that must still run.
    // Sensitivity checks usually find unchanged inputs. Compare the live
    // bytes with the saved planes before allocating either BigUint pair.
    fn input_matches(
        backend: &InterpBackend,
        signal: SignalSlot,
        lsb: usize,
        copy: SignalSlot,
    ) -> Option<bool> {
        use celox_runtime::timing::{StateView, planes_equal};
        let state = StateView::new(backend);
        // A select can be a few bits of a very large memory. Read the
        // corresponding element and both planes without packing the array.
        if (lsb != 0 || signal.width != copy.width || signal.array_layout.is_some())
            && let Some(input) = read_lane(backend, signal, lsb, copy.width)
            && let Some(saved) = read_lane(backend, copy, 0, copy.width)
        {
            return Some(input == saved);
        }
        let input = state.planes(signal)?;
        let saved = state.planes(copy)?;
        let input = if lsb == 0 && signal.width == copy.width && input.len() == saved.len() {
            input
        } else if !backend.four_state
            && lsb.is_multiple_of(8)
            && lsb.checked_add(copy.width)? <= signal.width
        {
            input.get(lsb / 8..lsb / 8 + saved.len())?
        } else {
            return None;
        };
        Some(planes_equal(input, saved, copy.width))
    }

    pub(super) fn pending(&self, backend: &InterpBackend) -> bool {
        self.sensitivity.values().any(|gate| {
            gate.inputs.iter().any(|&(signal, lsb, copy)| {
                if let Some(equal) = Self::input_matches(backend, signal, lsb, copy) {
                    return !equal;
                }
                let (value, mask) = backend.get_four_state(signal);
                let bits = low_mask(copy.width);
                ((value >> lsb) & &bits, (mask >> lsb) & bits) != backend.get_four_state(copy)
            })
        })
    }

    pub(super) fn changed(&self, backend: &mut InterpBackend, index: usize) -> bool {
        let Some(gate) = self.sensitivity.get(&index) else {
            return true;
        };
        let mut changed = backend.get_as::<u8>(gate.ran) == 0;
        for &(signal, lsb, copy) in &gate.inputs {
            let equal = Self::input_matches(backend, signal, lsb, copy);
            if equal == Some(true) {
                continue;
            }
            // If a selected lane changed, publish that lane directly. A
            // write must be as local to the selected element as the check.
            if equal == Some(false)
                && (lsb != 0 || signal.width != copy.width)
                && let Some((data, mask)) = read_lane(backend, signal, lsb, copy.width)
            {
                backend.set_four_state(copy, data.into(), mask.into());
                changed = true;
                continue;
            }
            let mut value = backend.get_four_state(signal);
            if copy.width != signal.width || lsb != 0 {
                let bits = low_mask(copy.width);
                value = ((value.0 >> lsb) & &bits, (value.1 >> lsb) & bits);
            }
            if equal == Some(false) || value != backend.get_four_state(copy) {
                backend.set_four_state(copy, value.0, value.1);
                changed = true;
            }
        }
        if changed {
            backend.set(gate.ran, 1u8);
        }
        changed
    }

    pub(super) fn sensitive(&self, index: usize) -> bool {
        self.sensitivity.contains_key(&index)
    }

    #[cfg(hotspot_jit)]
    pub(super) fn gated(&self, index: usize) -> bool {
        self.gated.contains_key(&index)
    }

    pub(super) fn needs_service(&self, index: usize) -> bool {
        self.slices.contains_key(&index) || self.gated.contains_key(&index)
    }

    pub(super) fn counters(&self, index: usize) -> Option<CountedRefs> {
        self.counters.get(&index).copied()
    }

    pub(super) fn observed(&self, index: usize) -> bool {
        self.observed[index]
    }

    pub(super) fn before(
        &self,
        backend: &InterpBackend,
        index: usize,
        signal: SignalSlot,
    ) -> Option<Value> {
        self.observed(index).then(|| backend.get_four_state(signal))
    }

    // Compare every changed slice, including X-to-Z transitions. The
    // gate is evaluated after the write, so it may read the destination.
    #[cfg(target_endian = "little")]
    pub(super) fn after_word(
        &self,
        backend: &mut InterpBackend,
        index: usize,
        old: (u64, u64),
        new: (u64, u64),
    ) {
        let changed = (old.0 ^ new.0) | (old.1 ^ new.1);
        if changed == 0 {
            return;
        }
        if let Some(counted) = self.counters.get(&index) {
            counted.bump_word(backend, old, new);
        }
        if let Some(terms) = self.gated.get(&index) {
            for term in terms {
                term.bump_word(backend, old, new);
            }
        }
        if let Some(slices) = self.slices.get(&index) {
            for slice in slices {
                if slice.lsb < 64 && (changed >> slice.lsb) & narrow_mask(slice.width) != 0 {
                    let count = backend.get_as::<u32>(slice.counter);
                    backend.set(slice.counter, count.wrapping_add(1));
                }
            }
        }
    }

    pub(super) fn after(
        &self,
        backend: &mut InterpBackend,
        index: usize,
        signal: SignalSlot,
        before: Option<Value>,
    ) {
        let Some(old) = before else {
            return;
        };
        let new = backend.get_four_state(signal);
        if let Some(counted) = self.counters.get(&index) {
            counted.bump(backend, &old, &new);
        }
        if let Some(terms) = self.gated.get(&index) {
            for term in terms {
                term.bump(backend, &old, &new);
            }
        }
        if let Some(slices) = self.slices.get(&index) {
            let changed = (old.0 ^ new.0) | (old.1 ^ new.1);
            for slice in slices {
                if !((&changed >> slice.lsb) & low_mask(slice.width)).is_zero() {
                    let count = backend.get_as::<u32>(slice.counter);
                    backend.set(slice.counter, count.wrapping_add(1));
                }
            }
        }
    }
}
