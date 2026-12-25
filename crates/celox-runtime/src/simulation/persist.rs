//! Checkpoints and state files of the scheduling state.

use std::{cmp::Reverse, collections::BinaryHeap};

use bit_set::BitSet;
use celox_design::edges::LEVEL_UNKNOWN;

use super::{ProcessWakeup, SimulationState};
use crate::{
    backend::{EventHandle, SimBackend},
    scheduler::{ClockDef, SimEvent},
    timing::ProcessState,
};

impl<B: SimBackend> SimulationState<B> {
    // Snapshots and schedule files still carry two sets of event IDs.
    fn sampled_events(&self, bit: u8) -> impl Iterator<Item = usize> + '_ {
        self.last_levels
            .iter()
            .enumerate()
            .filter_map(move |(id, level)| (level & bit != 0).then_some(id))
    }

    fn restore_samples(
        &mut self,
        high: impl Iterator<Item = usize>,
        unknown: impl Iterator<Item = usize>,
    ) {
        self.last_levels.fill(0);
        for id in high {
            if let Some(level) = self.last_levels.get_mut(id) {
                *level = 1;
            }
        }
        if self.four_state {
            for id in unknown {
                if let Some(level) = self.last_levels.get_mut(id) {
                    *level |= LEVEL_UNKNOWN;
                }
            }
        }
    }

    /// Capture the mutable scheduling state: time, pending events, clocks and
    /// the clock values edge detection compares against.
    pub fn snapshot(&self) -> SimulationSnapshot<B> {
        SimulationSnapshot {
            time: self.scheduler.time,
            clocks: self.scheduler.clocks.clone(),
            event_queue: self.scheduler.event_queue.clone(),
            last_clock_values: self.sampled_events(1).collect(),
            last_clock_unknown: self.sampled_events(LEVEL_UNKNOWN).collect(),
            process_wakeups: self.process_wakeups.clone(),
            process_state: self.queues.capture(&self.process_state),
            declarations_pending: self.declarations_pending,
            host_pending: self.host_pending,
            finished: self.finished,
            finalizing: self.finalizing,
        }
    }

    /// Return to a state captured by [`Self::snapshot`] on a state built for
    /// the same design.
    ///
    /// Event handles may point into the compiled code of the instance that took
    /// the snapshot, so `remap` translates each pending event into a handle of
    /// this instance. If an event cannot be translated, nothing is changed and
    /// that event is returned.
    pub fn restore(
        &mut self,
        snapshot: &SimulationSnapshot<B>,
        mut remap: impl FnMut(B::Event) -> Option<B::Event>,
    ) -> Result<(), B::Event> {
        let event_queue = snapshot
            .event_queue
            .iter()
            .map(|event| {
                Ok(SimEvent {
                    event_ref: remap(event.event_ref).ok_or(event.event_ref)?,
                    ..event.clone()
                })
            })
            .collect::<Result<_, B::Event>>()?;
        self.scheduler.time = snapshot.time;
        self.scheduler.clocks.clone_from(&snapshot.clocks);
        self.scheduler.event_queue = event_queue;
        self.restore_samples(
            snapshot.last_clock_values.iter(),
            snapshot.last_clock_unknown.iter(),
        );
        self.process_wakeups.clone_from(&snapshot.process_wakeups);
        self.process_state.clone_from(&snapshot.process_state);
        self.queues.restore(&mut self.process_state);
        self.rebuild_activation_models();
        // A checkpoint is taken between steps, when the children released
        // in the last one have all started; those a `$stop`, `$finish` or
        // error left to start here are not the checkpoint's.
        self.spawned.clear();
        self.declarations_pending = snapshot.declarations_pending;
        self.host_pending = snapshot.host_pending;
        self.finished = snapshot.finished;
        self.finalizing = snapshot.finalizing;
        self.stopped = false;
        self.suspended = None;
        Ok(())
    }
}

/// Scheduling state expressed with the event handles of one backend, so a
/// caller can translate it to and from names.
pub struct ScheduleParts<B: SimBackend> {
    pub time: u64,
    /// Periodic clocks and their periods.
    pub clocks: Vec<(B::Event, u64)>,
    /// Pending events, including those of periodic clocks.
    pub events: Vec<SimEvent<B>>,
    /// Pending events that a periodic clock re-schedules when they fire, with
    /// the number of identical such events.
    pub periodic: Vec<(SimEvent<B>, u64)>,
    /// Events whose signal was high when edge detection last sampled it.
    /// An x counts as high.
    pub high_events: Vec<B::Event>,
    /// Events whose signal was x or z when edge detection last sampled it.
    pub unknown_events: Vec<B::Event>,
    /// Suspended processes and the time each resumes at.
    pub process_wakeups: Vec<(usize, u64)>,
    /// Waiting and ready processes, queued nonblocking assignments and the
    /// counter values counted domains last triggered on.
    pub process_state: ProcessState,
    /// The host changed state the next step settles at the current time.
    pub host_pending: bool,
    /// A process requested the end of the simulation.
    pub finished: bool,
}

impl<B: SimBackend> SimulationState<B> {
    /// Express the scheduling state with `backend`'s event handles.
    pub fn export_schedule(&self, backend: &B) -> ScheduleParts<B> {
        let events = backend.id_to_event_slice();
        // In the order they fire, whatever order the queue holds them in.
        let mut queue: Vec<&SimEvent<B>> = self.scheduler.event_queue.iter().collect();
        queue.sort_by(|a, b| b.cmp(a).then(a.periodic.cmp(&b.periodic)));
        ScheduleParts {
            time: self.scheduler.time,
            clocks: self
                .scheduler
                .clocks
                .iter()
                .enumerate()
                .filter_map(|(id, clock)| Some((events[id], clock.as_ref()?.period)))
                .collect(),
            events: queue.iter().map(|&event| event.clone()).collect(),
            periodic: {
                // Identical periodic events once, with their number, in the
                // order of `events`.
                let mut periodic: Vec<(SimEvent<B>, u64)> = Vec::new();
                for &event in queue.iter().filter(|e| e.periodic) {
                    match periodic.iter_mut().find(|(known, _)| known == event) {
                        Some((_, count)) => *count += 1,
                        None => periodic.push((event.clone(), 1)),
                    }
                }
                periodic
            },
            high_events: self.sampled_events(1).map(|id| events[id]).collect(),
            unknown_events: self
                .sampled_events(LEVEL_UNKNOWN)
                .map(|id| events[id])
                .collect(),
            process_wakeups: {
                let mut wakeups = self
                    .process_wakeups
                    .iter()
                    .map(|&Reverse((time, process))| (process, time))
                    .collect::<Vec<_>>();
                wakeups.sort_unstable();
                wakeups
            },
            process_state: self.queues.capture(&self.process_state),
            host_pending: self.host_pending,
            finished: self.finished,
        }
    }

    /// Replace the scheduling state with `parts`, whose handles belong to
    /// this state's backend.
    pub fn import_schedule(&mut self, parts: ScheduleParts<B>) {
        self.scheduler.time = parts.time;
        self.scheduler.clocks.clear();
        for (event, period) in parts.clocks {
            let id = event.id();
            if id >= self.scheduler.clocks.len() {
                self.scheduler.clocks.resize(id + 1, None);
            }
            self.scheduler.clocks[id] = Some(ClockDef { period });
        }
        // Mark `count` pending events identical to each periodic one, the
        // first in the order of `events`.
        let mut events = parts.events;
        for event in &mut events {
            event.periodic = false;
        }
        for (periodic, count) in parts.periodic {
            for event in events
                .iter_mut()
                .filter(|event| !event.periodic && **event == periodic)
                .take(count as usize)
            {
                event.periodic = true;
            }
        }
        self.scheduler.event_queue = events.into_iter().collect();
        self.restore_samples(
            parts.high_events.into_iter().map(|e| e.id()),
            parts.unknown_events.into_iter().map(|e| e.id()),
        );
        self.process_wakeups = parts
            .process_wakeups
            .into_iter()
            .map(|(process, time)| Reverse((time, process)))
            .collect();
        self.process_state = parts.process_state;
        self.queues.restore(&mut self.process_state);
        self.rebuild_activation_models();
        self.spawned.clear();
        self.declarations_pending = self.process_wakeups.iter().any(|Reverse((_, index))| {
            self.model.processes[*index].kind == celox_design::ProcessKind::Initializer
        }) || self.queues.ready.iter().any(|index| {
            self.model.processes[index].kind == celox_design::ProcessKind::Initializer
        });
        self.host_pending = parts.host_pending;
        self.finished = parts.finished;
        self.finalizing = None;
        self.stopped = false;
        self.suspended = None;
    }
}

/// Scheduling state captured by [`SimulationState::snapshot`].
pub struct SimulationSnapshot<B: SimBackend> {
    time: u64,
    clocks: Vec<Option<ClockDef>>,
    event_queue: std::collections::BinaryHeap<SimEvent<B>>,
    last_clock_values: BitSet,
    last_clock_unknown: BitSet,
    process_wakeups: BinaryHeap<ProcessWakeup>,
    process_state: ProcessState,
    declarations_pending: bool,
    host_pending: bool,
    finished: bool,
    finalizing: Option<usize>,
}

impl<B: SimBackend> Clone for SimulationSnapshot<B> {
    fn clone(&self) -> Self {
        Self {
            time: self.time,
            clocks: self.clocks.clone(),
            event_queue: self.event_queue.clone(),
            last_clock_values: self.last_clock_values.clone(),
            last_clock_unknown: self.last_clock_unknown.clone(),
            process_wakeups: self.process_wakeups.clone(),
            process_state: self.process_state.clone(),
            declarations_pending: self.declarations_pending,
            host_pending: self.host_pending,
            finished: self.finished,
            finalizing: self.finalizing,
        }
    }
}

impl<B: SimBackend> SimulationSnapshot<B> {
    /// Simulation time at which the snapshot was taken.
    pub fn time(&self) -> u64 {
        self.time
    }
}

impl<B: SimBackend> SimulationState<B> {
    /// The scheduling state in a form that compares equal between two
    /// simulations of the same design exactly when they would continue
    /// alike: events by id rather than handle, queues in order, and only the
    /// waiting processes' waits.
    #[doc(hidden)]
    pub fn schedule_key(&self) -> ScheduleKey {
        let mut events: Vec<_> = self
            .scheduler
            .event_queue
            .iter()
            .map(|event| {
                (
                    event.time,
                    event.event_ref.id(),
                    event.signal,
                    event.next_val,
                    event.periodic,
                )
            })
            .collect();
        events.sort_unstable();
        let mut process_wakeups: Vec<_> = self
            .process_wakeups
            .iter()
            .map(|Reverse(wakeup)| *wakeup)
            .collect();
        process_wakeups.sort_unstable();
        let state = &self.process_state;
        ScheduleKey {
            time: self.scheduler.time,
            clocks: self
                .scheduler
                .clocks
                .iter()
                .map(|clock| clock.as_ref().map(|clock| clock.period))
                .collect(),
            events,
            high_events: self.sampled_events(1).collect(),
            unknown_events: self.sampled_events(LEVEL_UNKNOWN).collect(),
            process_wakeups,
            waiters: state
                .waiters
                .iter()
                .map(|(process, waiter)| (process, waiter.clone()))
                .collect(),
            ready: self.queues.ready.iter().collect(),
            deferred_ready: state.deferred_ready.iter().copied().collect(),
            inactive: state.inactive.iter().copied().collect(),
            nba_queue: state.nba_queue.clone(),
            delayed_nba: state.delayed_nba.clone(),
            named_events: state.events.clone(),
            nba_observers: state.nba_observers.clone(),
            armed_triggers: state.armed_triggers.clone(),
            delayed_events: state.delayed_events.clone(),
            nba_events: state.nba_events[state.delivered_nba_events..].to_vec(),
            reactive: self.queues.reactive.iter().collect(),
            observed: self.queues.observed.iter().collect(),
            re_inactive: state.re_inactive.iter().copied().collect(),
            re_nba_queue: state.re_nba_queue.clone(),
            domain_counters: state.domain_counters.clone(),
            activations: state.activations.clone(),
            cells: state.cells.clone(),
            declarations_pending: self.declarations_pending,
            host_pending: self.host_pending,
            finished: self.finished,
            finalizing: self.finalizing,
            stopped: self.stopped,
            suspended: self.suspended.is_some(),
        }
    }
}

/// See [`SimulationState::schedule_key`].
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleKey {
    pub time: u64,
    pub clocks: Vec<Option<u64>>,
    /// Pending events as (time, event id, signal, value, periodic).
    pub events: Vec<(u64, usize, crate::SignalSlot, u8, bool)>,
    pub high_events: Vec<usize>,
    pub unknown_events: Vec<usize>,
    /// Processes waiting for a time, as (time, process).
    pub process_wakeups: Vec<(u64, usize)>,
    pub waiters: Vec<(usize, super::Waiter)>,
    pub ready: Vec<usize>,
    pub deferred_ready: Vec<usize>,
    pub inactive: Vec<usize>,
    pub nba_queue: Vec<super::NbaUpdate>,
    pub nba_observers: Vec<usize>,
    pub armed_triggers: std::collections::BTreeMap<u64, crate::timing::ArmedEventTrigger>,
    pub named_events: std::collections::BTreeMap<u32, crate::timing::NamedEvent>,
    pub delayed_events: std::collections::BTreeMap<u64, Vec<crate::timing::NbaEvent>>,
    pub nba_events: Vec<crate::timing::NbaEvent>,
    pub delayed_nba: std::collections::BTreeMap<u64, Vec<(bool, super::NbaUpdate)>>,
    pub reactive: Vec<usize>,
    pub observed: Vec<usize>,
    pub re_inactive: Vec<usize>,
    pub re_nba_queue: Vec<super::NbaUpdate>,
    pub domain_counters: Vec<[u32; 3]>,
    pub activations: Vec<super::Activation>,
    pub cells: Vec<crate::timing::Value>,
    pub declarations_pending: bool,
    pub host_pending: bool,
    pub finished: bool,
    pub finalizing: Option<usize>,
    pub stopped: bool,
    pub suspended: bool,
}

/// Pointer-free encoding of a checkpoint's scheduler. Unlike a portable state
/// file this includes live fork activations and lexical cells. Its schema is
/// private to the checkpoint container version.
#[doc(hidden)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PersistedSimulationSnapshot {
    time: u64,
    clocks: Vec<Option<ClockDef>>,
    events: Vec<(u64, usize, crate::SignalSlot, u8, bool)>,
    high: Vec<usize>,
    unknown: Vec<usize>,
    wakeups: Vec<ProcessWakeup>,
    processes: ProcessState,
    declarations_pending: bool,
    host_pending: bool,
    finished: bool,
    finalizing: Option<usize>,
}

impl<B: SimBackend> SimulationSnapshot<B> {
    #[doc(hidden)]
    pub fn persisted(&self) -> PersistedSimulationSnapshot {
        PersistedSimulationSnapshot {
            time: self.time,
            clocks: self.clocks.clone(),
            events: self
                .event_queue
                .iter()
                .map(|event| {
                    (
                        event.time,
                        event.event_ref.id(),
                        event.signal,
                        event.next_val,
                        event.periodic,
                    )
                })
                .collect(),
            high: self.last_clock_values.iter().collect(),
            unknown: self.last_clock_unknown.iter().collect(),
            wakeups: self.process_wakeups.iter().copied().collect(),
            processes: self.process_state.clone(),
            declarations_pending: self.declarations_pending,
            host_pending: self.host_pending,
            finished: self.finished,
            finalizing: self.finalizing,
        }
    }
}

impl PersistedSimulationSnapshot {
    /// Bind event IDs to the receiving compiled instance; machine-code addresses
    /// never occur in the file.
    ///
    /// # Safety
    /// This record must have been produced from a valid snapshot for the same
    /// design. Its process state contains raw state-memory offsets.
    #[doc(hidden)]
    pub unsafe fn bind<B: SimBackend>(self, events: &[B::Event]) -> Option<SimulationSnapshot<B>> {
        if self.clocks.len() > events.len()
            || self
                .high
                .iter()
                .chain(&self.unknown)
                .any(|&id| id >= events.len())
        {
            return None;
        }
        let event_queue = self
            .events
            .into_iter()
            .map(|(time, id, signal, next_val, periodic)| {
                Some(SimEvent {
                    time,
                    event_ref: *events.get(id)?,
                    signal,
                    next_val,
                    periodic,
                })
            })
            .collect::<Option<_>>()?;
        Some(SimulationSnapshot {
            time: self.time,
            clocks: self.clocks,
            event_queue,
            last_clock_values: self.high.into_iter().collect(),
            last_clock_unknown: self.unknown.into_iter().collect(),
            process_wakeups: self.wakeups.into_iter().collect(),
            process_state: self.processes,
            declarations_pending: self.declarations_pending,
            host_pending: self.host_pending,
            finished: self.finished,
            finalizing: self.finalizing,
        })
    }
}
