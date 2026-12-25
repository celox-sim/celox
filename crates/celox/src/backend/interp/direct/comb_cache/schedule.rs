//! Publish the scheduling loop and its drivers as a single entry. The
//! direct cache owns the pending set and snapshots throughout execution.
//! A hole (e.g. a driver with a call) returns its ordinal to the same
//! ordered pass. Feedback ranges keep their regular fixed-point boundary.
use super::*;
use crate::backend::compile_cancel::CompileCancel;
use crate::backend::native::scalar_driver::{
    Counter, Output,
    schedule::{
        self, Action, Driver, Layout, PageBuilder, PreparedPage, Progress, Schedule, Watch,
    },
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

// Assemble only newly active drivers. Inspecting the entire design for
// every batch makes the total cost quadratic in the number of drivers.
// Bound both page size and fanout so compilation cannot grow quadratically
// on designs with a single heavily shared word.
const BATCH: usize = 64;
// Do not compile drivers selected only during initial settling.
const VISITS: u8 = 6;
// An in-flight page can be busy with other drivers or omit this one.
// Bound the extra visits before the individual compiler may claim it.
const MAX_WARMUP: u8 = 96;
// A driver can become native after the page compiler has examined it.
// Offer its existing code to the scheduler at most once.
const LINKED: u8 = u8::MAX;
const PAGE_ENTRIES: usize = 2048;
const MAX_LISTENERS: usize = 192;

#[derive(Default)]
pub(super) struct NativePass {
    code: Option<Schedule>,
    visits: Vec<u8>,
    candidates: Vec<usize>,
    pending: Option<mpsc::Receiver<Compiled>>,
    #[cfg(test)]
    runs: usize,
    #[cfg(test)]
    expressions: usize,
}

// Only immutable design data crosses the worker boundary. In particular
// there are no references to the running state, pending bits or JIT pages.
struct Candidate {
    index: usize,
    source: Source,
    writes: Vec<Watch>,
    activity: Vec<(usize, u64)>,
}

enum Source {
    Wire(Action<'static>),
    Expression,
    Linked { self_read: bool },
}

struct Compiled {
    page: Option<PreparedPage>,
    assignments: usize,
    time: Duration,
}

impl WireRead {
    fn action(
        self,
        target: usize,
        counters: Option<&celox_runtime::timing::CountedRefs>,
        four_state: bool,
    ) -> Option<Action<'static>> {
        let mut out = Output {
            offset: target,
            width: self.width,
            four_state: self.plane != 0,
            changes: None,
            rises: None,
            falls: None,
        };
        if let Some(c) = counters {
            for (slot, value) in [
                (&mut out.changes, c.changes),
                (&mut out.rises, c.rises),
                (&mut out.falls, c.falls),
            ] {
                if let Some(v) = value {
                    if v.width != 32 || v.array_layout.is_some() {
                        return None;
                    }
                    *slot = Some(Counter {
                        offset: v.offset,
                        four_state: four_state && v.is_4state,
                    });
                }
            }
        }
        Action::wire(self.source, self.plane, self.shift, out)
    }
}

impl Cache {
    #[cfg(test)]
    pub(in crate::backend::interp) fn scheduled_passes(&self) -> (usize, usize) {
        (self.native.runs, self.native.expressions)
    }

    // Queue the driver once. Keep running its bound expression while
    // a page is being prepared, so a busy worker does not trigger a
    // second compilation on the simulation thread. A sparse tail below
    // the batch threshold can start individual compilation immediately.
    #[inline]
    pub(in crate::backend::interp::direct) fn record_warmup(&mut self, index: usize) -> bool {
        let Some(n) = self.native.visits.get_mut(index) else {
            return false;
        };
        if *n >= MAX_WARMUP {
            return false;
        }
        if *n >= VISITS && self.native.pending.is_none() && self.native.candidates.len() < BATCH {
            // Do not resume warmup when a later page arrives. A native
            // entry for this expression might already be installed.
            *n = MAX_WARMUP;
            return false;
        }
        *n += 1;
        if *n == VISITS {
            self.native.candidates.push(index);
        }
        true
    }

    #[inline]
    pub(in crate::backend::interp::direct) fn link_driver(&mut self, index: usize) {
        if let Some(n) = self.native.visits.get_mut(index)
            && *n != LINKED
        {
            *n = LINKED;
            self.native.candidates.push(index);
        }
    }

    fn candidate(&self, i: usize, four_state: bool) -> Option<Candidate> {
        let linked = self.native.visits.get(i) == Some(&LINKED);
        let entry = self.entries[i].as_ref()?;
        if entry.always
            || (entry.self_read && !linked)
            || entry.outputs.is_empty()
            || entry.outputs.len() > 12
            || self.memory_reads.contains_key(&i)
        {
            return None;
        }
        let source = if linked {
            Source::Linked {
                self_read: entry.self_read,
            }
        } else {
            match &self.bindings[i] {
                Binding::Wire(copy) => Source::Wire(copy.read.action(
                    copy.target,
                    copy.counters.as_deref(),
                    four_state,
                )?),
                Binding::Lane(lane) => match lane.wire() {
                    Some((read, target)) => Source::Wire(read.action(target, None, four_state)?),
                    None => Source::Expression,
                },
                Binding::Other => Source::Expression,
            }
        };
        let activity = self.waits.driver_blocks(i)?;
        let ids = &self.outputs[entry.outputs.clone()];
        if activity.len()
            + ids
                .iter()
                .map(|&snapshot| self.words[snapshot].listeners.len())
                .sum::<usize>()
            > MAX_LISTENERS
        {
            return None;
        }
        let writes = ids
            .iter()
            .map(|&snapshot| {
                let word = &self.words[snapshot];
                let listeners = self.listeners[word.listeners.clone()]
                    .iter()
                    .map(|l| schedule::Listener {
                        block: l.block,
                        bits: l.statements,
                        mask: l.mask,
                    })
                    .collect();
                Watch {
                    word: word.index,
                    snapshot,
                    listeners,
                }
            })
            .collect();
        Some(Candidate {
            index: i,
            source,
            activity: activity.to_vec(),
            writes,
        })
    }

    pub(in crate::backend::interp::direct) fn prepare_schedule(
        &mut self,
        backend: &mut InterpBackend,
        signals: &Arc<Vec<SignalSlot>>,
        observer: &Arc<Observer>,
        statements: &Arc<Vec<Stmt>>,
    ) {
        let Some(runtime) = backend.hotspots.as_mut() else {
            return;
        };
        if self.entries.is_empty()
            || self.bindings.len() != self.entries.len()
            || backend.layout.trace.is_some()
            || backend.layout.settle.is_some()
            || runtime.pass_budget() == 0
        {
            return;
        }
        if self.native.visits.is_empty() && self.native.code.is_none() {
            self.native.visits.resize(self.entries.len(), 0);
        }
        if let Some(rx) = &self.native.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {}
                Ok(done) => {
                    let installed = done.page.and_then(|page| {
                        self.native
                            .code
                            .as_mut()?
                            .install(page, runtime.pass_budget())
                    });
                    let count = if installed.is_some() {
                        done.assignments
                    } else {
                        0
                    };
                    runtime.record_pass(installed.unwrap_or_default(), count, done.time);
                    #[cfg(test)]
                    {
                        self.native.expressions += count;
                    }
                }
            }
            self.native.pending = None;
        }
        if self.native.candidates.len() < BATCH {
            return;
        }
        let n = self.native.candidates.len().min(PAGE_ENTRIES);
        let base = self.native.candidates.len() - n;
        let ids = &mut self.native.candidates[base..];
        ids.sort_unstable();
        let Some((batch, rx)) = self.page(backend.memory.len_words(), base, backend.four_state)
        else {
            self.native.candidates.truncate(base);
            return;
        };
        let budget = runtime.pass_budget();
        let signals = signals.clone();
        let statements = statements.clone();
        let observer = observer.clone();
        // Keep the indices until the worker accepts the request.
        let submitted = runtime.plan_direct(
            EntryKey::Comb,
            Box::new(move |_, cancel| {
                batch.compile(&signals, &observer, &statements, budget, cancel);
            }),
        );
        if submitted {
            self.native.pending = Some(rx);
            self.native.candidates.truncate(base);
        }
    }

    // Prepare at most one page of assignments for a small dense plan.
    // A worker can build it before lowering the full scheduler. Live
    // state, pending drivers and feedback boundaries stay on this thread.
    pub(in crate::backend::interp::direct) fn warm_schedule(
        &mut self,
        state: usize,
        feedback: &[celox_frontend_core::direct::Feedback],
    ) -> Option<Batch> {
        if !(BATCH..=1024).contains(&self.entries.len())
            || self.bindings.len() != self.entries.len()
        {
            return None;
        }
        // The sparse visitor skips whole feedback components. Preserve
        // the same holes when binding drivers before the first visit.
        debug_assert!(self.native.candidates.is_empty());
        let mut cursor = 0;
        for group in feedback {
            self.native.candidates.extend(cursor..group.range.start);
            cursor = group.range.end;
        }
        self.native.candidates.extend(cursor..self.entries.len());
        // Eager clock preparation only runs in four-state mode.
        let page = self.page(state, 0, true);
        self.native.candidates = Vec::new();
        let (batch, rx) = page?;
        self.native.pending = Some(rx);
        Some(batch)
    }

    pub(in crate::backend::interp::direct) fn has_schedule(&self) -> bool {
        self.native.code.is_some()
    }

    fn page(
        &mut self,
        state: usize,
        base: usize,
        four_state: bool,
    ) -> Option<(Batch, mpsc::Receiver<Compiled>)> {
        let start = Instant::now();
        let layout = Layout {
            state,
            pending: self.pending.len(),
            previous: self.previous.len(),
            activity: self.waits.activity_words().len(),
        };
        if self.native.code.is_none() {
            self.native.code = Schedule::to_end(self.entries.len(), layout);
        }
        let code = self.native.code.as_ref()?;
        let target = code.builder();

        // A driver can finish individual compilation while its earlier
        // candidate is queued or being compiled on another page.
        let batch: Vec<_> = self.native.candidates[base..]
            .chunk_by(|a, b| a == b)
            .map(|group| group[0])
            .filter(|&i| !code.has(i))
            .filter_map(|i| self.candidate(i, four_state))
            .collect();
        if batch.is_empty() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        Some((
            Batch {
                four_state,
                target,
                layout,
                candidates: batch,
                tx,
                setup: start.elapsed(),
            },
            rx,
        ))
    }

    #[inline]
    pub(in crate::backend::interp::direct) fn scheduled(
        &mut self,
        backend: &mut InterpBackend,
        cursor: usize,
        end: usize,
    ) -> Option<Exec<Progress>> {
        let code = self.native.code.as_ref()?;
        // Avoid a native round trip when this word starts with a
        // driver that still belongs to the interpreter. Leave its
        // pending bit set until the ordered pass has executed it.
        let bits = self.pending[cursor / 64] & (u64::MAX << (cursor % 64));
        if bits != 0 {
            let first = (cursor & !63) + bits.trailing_zeros() as usize;
            if first < end && !code.has(first) {
                return Some(Ok(Progress {
                    cursor: first,
                    calls: 0,
                    processed: 0,
                }));
            }
        }
        let runtime = backend.hotspots.as_mut()?;
        let mut failure = None;
        let progress = code.run_with(
            backend.memory.as_mut_slice(),
            &mut self.pending,
            &mut self.previous,
            self.waits.activity_words(),
            cursor..end,
            |id, memory| match runtime.linked_driver(id, memory) {
                Ok(()) => true,
                Err(e) => {
                    failure = Some(e);
                    false
                }
            },
        )?;
        runtime.record_driver_calls(progress.calls);
        #[cfg(test)]
        {
            self.native.runs += usize::from(progress.processed > 0);
        }
        Some(failure.map_or(Ok(progress), Err))
    }
}

pub(in crate::backend::interp::direct) struct Batch {
    four_state: bool,
    target: PageBuilder,
    layout: Layout,
    candidates: Vec<Candidate>,
    tx: mpsc::Sender<Compiled>,
    setup: Duration,
}

impl Batch {
    pub(in crate::backend::interp::direct) fn compile(
        self,
        signals: &[SignalSlot],
        observer: &Observer,
        statements: &[Stmt],
        budget: usize,
        cancel: &CompileCancel,
    ) {
        if cancel.is_cancelled() {
            return;
        }
        let Self {
            four_state,
            target,
            layout,
            candidates: batch,
            tx,
            setup,
        } = self;
        let start = Instant::now();
        let mut assignments = 0;
        let (actions, activity): (Vec<_>, Vec<_>) = batch
            .into_iter()
            .map(|c| ((c.index, c.source, c.writes), c.activity))
            .unzip();
        let drivers = actions
            .into_iter()
            .zip(&activity)
            .filter_map(|((i, source, writes), active)| {
                // The individual compiler can win the race with this
                // page. Still emit a simple assignment in place to avoid
                // a callback on every visit. A self-read needs the linked
                // action so its own pending bit survives the write.
                let linked = matches!(source, Source::Linked { .. });
                let bind = || {
                    let (ops, out) =
                        super::super::jit::bind(signals, observer, i, &statements[i], four_state)?;
                    Some(Action::expression(ops, out))
                };
                let (action, scalar) = match source {
                    Source::Wire(action) => (action, false),
                    Source::Expression => (bind()?, true),
                    Source::Linked { self_read: true } => (Action::linked(true), false),
                    Source::Linked { self_read: false } => {
                        bind().map_or_else(|| (Action::linked(false), false), |a| (a, true))
                    }
                };
                let mut driver = Driver {
                    action,
                    writes,
                    activity: active,
                };
                if driver.valid(layout) {
                    assignments += usize::from(scalar);
                } else if scalar && linked {
                    // Direct scalar addressing can be more restrictive
                    // than the existing compiled entry on large images.
                    driver.action = Action::linked(false);
                    if !driver.valid(layout) {
                        return None;
                    }
                } else {
                    return None;
                }
                Some((i, driver))
            })
            .collect::<Vec<_>>();
        if !cancel.is_cancelled() {
            // Each driver has one assignment. The cache reconciles
            // unrelated stores before running the next pass.
            let page = target.prepare_assignments(&drivers, budget);
            let _ = tx.send(Compiled {
                page,
                assignments,
                time: setup + start.elapsed(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_assignments_can_overtake_individual_compilation() {
        // Steer the same assignment through all three outcomes without
        // depending on which JIT worker happens to finish first.
        let mut source = String::from("module Top(input logic [7:0] a");
        for i in 0..BATCH {
            source.push_str(&format!(", output logic [7:0] q{i}"));
        }
        source.push_str(");");
        for i in 0..BATCH {
            source.push_str(&format!("assign q{i} = a + 8'd{};", i + 1));
        }
        source.push_str("endmodule");
        for four_state in [false, true] {
            let mut sim = crate::Simulation::from_sv_sources(
                vec![(source.as_str(), std::path::Path::new("page.sv"))],
                "Top",
            )
            .four_state(four_state)
            .build_interpreter()
            .unwrap();
            let backend = &mut sim.simulator.backend;
            let state = backend.memory.len_words();
            let plan = backend.direct.as_mut().unwrap();
            let cache = &mut plan.cache;
            cache.native.visits.resize(plan.comb.len(), 0);
            for i in 0..3 {
                cache.link_driver(i);
            }
            // The linked path handles self-rescheduling and statements
            // that cannot be represented by a scalar assignment.
            cache.entries[1].as_mut().unwrap().self_read = true;
            let mut statements = plan.comb[..3].to_vec();
            statements[2] = Stmt::Block(vec![statements[2].clone()]);
            let (batch, rx) = cache.page(state, 0, four_state).unwrap();
            batch.compile(
                &plan.signals,
                &plan.observer,
                &statements,
                usize::MAX,
                &CompileCancel::new(),
            );
            let done = rx.recv().unwrap();
            assert_eq!(done.assignments, 1);
            let pass = cache.native.code.as_mut().unwrap();
            pass.install(done.page.unwrap(), usize::MAX).unwrap();
            cache.pending.fill(0);
            cache.pending[0] = 7;
            let mut callbacks = Vec::new();
            let progress = pass
                .run_with(
                    &mut vec![0; state],
                    &mut cache.pending,
                    &mut cache.previous,
                    cache.waits.activity_words(),
                    0..plan.comb.len(),
                    |id, _| {
                        callbacks.push(id);
                        true
                    },
                )
                .unwrap();
            assert_eq!(progress.processed, 3);
            assert_eq!(callbacks, [1, 2]);
            assert!(cache.pending.iter().all(|&w| w == 0));
        }
    }

    #[test]
    fn page_warmup_queues_once_and_releases_uncompiled_drivers() {
        let mut cache = Cache::default();
        cache.native.visits = vec![0; 2];
        for i in 0..2 {
            for _ in 0..VISITS {
                assert!(cache.record_warmup(i));
            }
        }
        // A small tail stays eligible for individual compilation.
        assert!(!cache.record_warmup(0));
        let (_tx, rx) = mpsc::channel();
        cache.native.pending = Some(rx);
        assert!(!cache.record_warmup(0));
        assert!(cache.record_warmup(1));
        assert_eq!(cache.native.candidates, [0, 1]);
        cache.native.pending = None;
        assert!(!cache.record_warmup(1));
    }

    #[test]
    fn page_warmup_never_starves_individual_compilation() {
        let mut cache = Cache::default();
        cache.native.visits = vec![0; BATCH];
        for i in 0..BATCH {
            for _ in 0..VISITS {
                assert!(cache.record_warmup(i));
            }
        }
        for _ in VISITS..MAX_WARMUP {
            assert!(cache.record_warmup(0));
        }
        assert!(!cache.record_warmup(0));
        assert_eq!(cache.native.candidates.len(), BATCH);
    }
}
