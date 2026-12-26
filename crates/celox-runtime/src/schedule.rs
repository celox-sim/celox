//! A design's scheduling facts resolved against one backend.

use celox_design::{DomainKind, HostRequestKind, InstanceId, ProcessOp, schedule::ScheduleModel};
use fxhash::{FxHashMap, FxHashSet};

use crate::{
    AbsoluteAddr, EventDomain, EventInfo, HostWatch, SignalSlot,
    backend::{EventHandle, SimBackend},
    timing::{
        CountedDomainRefs, CountedRefs, GateCounterRefs, GateRefs, GatedWriteRefs, NbaSiteRefs,
        ProbeRefs, ProcessRefs, TermRefs,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rearm {
    Dynamic,
    FirstWait,
    AfterInitialDelay,
}

/// Scalar sources ordered by byte offset, then topology position. A
/// four-state source has entries for both its value and its unknown bit.
pub(crate) struct EventSources(Vec<(usize, usize)>);

impl EventSources {
    pub(crate) fn overlapping(
        &self,
        signal: SignalSlot,
        four_state: bool,
    ) -> impl Iterator<Item = usize> + '_ {
        let plane = signal
            .array_layout
            .map_or_else(|| signal.width.div_ceil(8), |layout| layout.plane_size);
        let size = if four_state && signal.is_4state {
            plane * 2
        } else {
            plane
        };
        let start = self
            .0
            .partition_point(|&(offset, _)| offset < signal.offset);
        self.0[start..]
            .iter()
            .take_while(move |&&(offset, _)| offset < signal.offset + size)
            .map(|&(_, position)| position)
    }
}

/// Possible terms of a single-site control touched by one active writer.
/// Multiple sites keep their full occurrence check.
#[derive(Clone, Copy)]
pub(crate) struct WaitListener {
    pub(crate) process: usize,
    pub(crate) terms: u64,
}

/// The facts a timed simulation keeps but never changes: event signals,
/// domain kinds and kernels by event ID, counted signals and process sites,
/// all resolved from a [`ScheduleModel`] against a backend.
pub struct ResolvedSchedule<B: SimBackend> {
    /// Event signals in evaluation order and their event IDs, `usize::MAX`
    /// for a signal without one.
    pub(crate) topo_signals: Vec<(SignalSlot, usize)>,
    /// Byte offsets, unknown-bit selectors and event IDs in the same order, for
    /// schedules whose edge sources are all scalar and contiguous.
    pub(crate) scalar_events: Option<Vec<(usize, u8, usize)>>,
    /// The value and mask bytes of four-state scalars packed in event
    /// order, when the same order also indexes the edge baselines.
    pub(crate) event_bytes: Option<std::ops::Range<usize>>,
    pub(crate) domain_kinds: Vec<Option<DomainKind>>,
    pub(crate) event_info: Vec<EventInfo<B>>,
    pub(crate) signal_to_ids: FxHashMap<SignalSlot, Vec<usize>>,
    pub(crate) signal_index_by_id: Vec<usize>,
    /// The description of each process by activation: a kernel's, which
    /// the activations it spawns share.
    pub(crate) processes: Vec<std::sync::Arc<ProcessRefs>>,
    /// A kernel may call tasks belonging to different instances. Bind
    /// each block at its relocated counter, including aliases in callers.
    pub(crate) block_owners: FxHashMap<(usize, SignalSlot), (InstanceId, Option<u64>)>,
    pub(crate) rearm: Vec<Rearm>,
    /// For large static wait sets, map a single write to the kernels
    /// that can observe it. Offsets narrow the search; terms still check
    /// the exact signal and the currently armed site.
    pub(crate) waits_by_offset: Option<FxHashMap<usize, Vec<usize>>>,
    /// Possible listeners for each kernel's active-region writes.
    /// None requires a scan, an empty list includes pure NBA producers.
    pub(crate) wait_listeners: Vec<Option<Vec<WaitListener>>>,
    /// Scalar event sources reachable from the active writes of each kernel,
    /// in topology order. An unknown write set requires a full observation.
    pub(crate) process_events: Vec<Option<Vec<usize>>>,
    pub(crate) event_sources: Option<EventSources>,
    /// The kernels of program instances, in declaration order.
    pub(crate) program_processes: Vec<usize>,
    /// The `iff` gate of each term by process, wait site and term; empty
    /// when no wait has one, and a site without one has no entries.
    pub(crate) wait_gates: Vec<Vec<Vec<Option<GateRefs>>>>,
    /// The gated terms with counters by the offset of their signal, which
    /// the runtime's writes of the signal bump.
    pub(crate) gated_writes: FxHashMap<usize, Vec<GatedWriteRefs>>,
    /// Counted signals and the domains their counters trigger.
    pub(crate) counted: Vec<CountedDomainRefs>,
    pub(crate) counted_by_offset: FxHashMap<usize, usize>,
    /// Each counter that triggers a domain: the counter, the event id, and
    /// where its last seen value is kept ([`ProcessState::domain_counters`]).
    pub(crate) counted_triggers: Vec<CountedTrigger>,
    /// A short byte range covering all the trigger counters, when dense.
    pub(crate) counter_bytes: Option<std::ops::Range<usize>>,
    /// Occurrence probes by the offset of their signal.
    pub(crate) probes_by_offset: FxHashMap<usize, Vec<ProbeRefs>>,
    pub(crate) has_named_waits: bool,
    /// Process order is also the publication order for staged NBAs.
    pub(crate) flagged_processes: Vec<usize>,
    /// Per event ID, the event IDs of clocks computed combinationally from
    /// the event's signal. Empty when the design has none.
    pub(crate) combinational_derived: Vec<Box<[usize]>>,
    /// Some event domain signal is computed by combinational logic, so host
    /// writes to non-event inputs may trigger an edge once settled.
    pub(crate) has_combinational_events: bool,
    /// The design has process kernels. Without them, a round is the batch
    /// step and skips every process check.
    pub(crate) timed: bool,
    /// Canonical event IDs whose evaluation commits their blocking results.
    pub(crate) active_commits: bit_set::BitSet,
    /// Signals the current time is stored into before each round.
    pub(crate) time_slots: Vec<SignalSlot>,
    /// Sampled variables and their copies, captured before entering a later timestamp.
    pub(crate) sample_shadows: Vec<(SignalSlot, SignalSlot)>,
    /// The compiled scheduler refreshes the sampled copies at every slot
    /// it starts, so compiled runs need not stop at each timestamp for
    /// the runtime to refresh them.
    pub(crate) refreshes_sample_shadows: bool,
    /// The compiled scheduler, when one was generated.
    pub(crate) scheduler: Option<SchedulerRefs>,
    /// Per process kernel, why the compiled scheduler does not run it, or
    /// `None` when it does. Empty when no scheduler was considered.
    pub(crate) kernel_fallback: Vec<Option<String>>,
}

/// A design's compiled scheduler resolved against a backend: its process
/// unit and the slots it exchanges a run with.
/// A set of the compiled scheduler's events, by their bit in `levels`: one
/// 64-bit word per 64 events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EventMask(Vec<u64>);

impl EventMask {
    /// The set of the events at `bits`.
    pub(crate) fn of(bits: impl IntoIterator<Item = usize>) -> Self {
        let mut mask = Self::default();
        for bit in bits {
            let word = bit / 64;
            if mask.0.len() <= word {
                mask.0.resize(word + 1, 0);
            }
            mask.0[word] |= 1 << (bit % 64);
        }
        mask
    }

    pub(crate) fn union(&self, other: &Self) -> Self {
        let (long, short) = if self.0.len() >= other.0.len() {
            (self, other)
        } else {
            (other, self)
        };
        let mut union = long.clone();
        for (word, other) in union.0.iter_mut().zip(&short.0) {
            *word |= other;
        }
        union
    }

    /// The events of `self` not in `other`.
    pub(crate) fn difference(&self, other: &Self) -> Self {
        let mut difference = self.clone();
        for (word, other) in difference.0.iter_mut().zip(&other.0) {
            *word &= !other;
        }
        difference
    }

    pub(crate) fn intersects(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }
}

pub(crate) struct SchedulerRefs {
    pub(crate) unit: usize,
    pub(crate) limit: SignalSlot,
    pub(crate) now: SignalSlot,
    pub(crate) next: SignalSlot,
    pub(crate) exit: SignalSlot,
    pub(crate) exit_arg: SignalSlot,
    pub(crate) finish: SignalSlot,
    pub(crate) dirty: SignalSlot,
    pub(crate) count: SignalSlot,
    pub(crate) budget: SignalSlot,
    pub(crate) runtime_events: SignalSlot,
    pub(crate) current: SignalSlot,
    pub(crate) levels: SignalSlot,
    pub(crate) unknown_levels: SignalSlot,
    pub(crate) ready: SignalSlot,
    /// The wake and waiting slots of each kernel the scheduler runs, by
    /// process index. A kernel waits for its wake time when its status is
    /// a delay.
    pub(crate) wake: Vec<Option<(SignalSlot, SignalSlot)>>,
    /// The waiting and baseline slots of each kernel the scheduler runs that
    /// waits for edges, by process index, with the index of the edge of
    /// each of its wait sites (`ProcessModel::wait_terms`).
    pub(crate) waits: Vec<Option<(SignalSlot, SignalSlot, Vec<usize>)>>,
    /// Raw-plane snapshots by process and wait site. The active site's full
    /// index selects the encoding, independently of the compact fast path.
    pub(crate) raw_waits: Vec<Option<Vec<celox_design::schedule::CompiledWaitLayout>>>,
    /// The number of such kernels.
    pub(crate) wait_kernels: usize,
    /// The bit of each kernel the scheduler runs in its ready mask: its
    /// place among them in kernel order.
    pub(crate) ordinals: Vec<Option<u32>>,
    /// The event ids of the bits of `levels`.
    pub(crate) events: Vec<usize>,
    /// The event id and signal of each host clock the scheduler may run,
    /// in the order of its clock slots.
    pub(crate) clocks: Vec<(usize, SignalSlot)>,
    /// Per process kernel, the bits of `levels` of the events it writes.
    pub(crate) kernel_events: Vec<EventMask>,
    /// Per process kernel, whether a domain may wake one of its waits
    /// (`SchedulerSchema::domain_waits`).
    pub(crate) domain_waits: Vec<bool>,
    /// Per clock slot, the bit of `levels` of its event.
    pub(crate) clock_events: Vec<EventMask>,
    /// The bits of `levels` of clocks derived from the others, which any
    /// slot may change.
    pub(crate) derived_events: EventMask,
    pub(crate) clock_next: SignalSlot,
    pub(crate) clock_period: SignalSlot,
    pub(crate) clock_value: SignalSlot,
    pub(crate) clock_armed: SignalSlot,
}

impl SchedulerRefs {
    /// The low word of `exit_arg`, where an exit that names a clock stores
    /// its index. The slot is wider when it holds the edges of more than 64
    /// events.
    pub(crate) fn exit_index(&self) -> SignalSlot {
        SignalSlot {
            width: self.exit_arg.width.min(celox_design::SCHEDULER_TIME_WIDTH),
            ..self.exit_arg
        }
    }

    pub(crate) fn counter_baseline(
        &self,
        signal: usize,
        kind: celox_design::CounterKind,
    ) -> SignalSlot {
        SignalSlot {
            offset: self.levels.offset
                + self.unknown_levels.width / 8
                + (signal * 3 + crate::timing::kind_index(kind)) * 4,
            width: 32,
            is_4state: false,
            array_layout: None,
        }
    }

    /// Element `bit` of the per-clock slot `slots`.
    pub(crate) fn clock_element(slots: SignalSlot, bit: usize) -> SignalSlot {
        let width = celox_design::SCHEDULER_TIME_WIDTH;
        SignalSlot {
            offset: slots.offset + bit * width / 8,
            width,
            is_4state: false,
            array_layout: None,
        }
    }

    /// The clock slot that runs a scheduled `event` of `signal`, if any.
    pub(crate) fn clock_of(&self, event: usize, signal: SignalSlot) -> Option<usize> {
        self.clocks
            .iter()
            .position(|&(id, clock)| id == event && clock == signal)
    }
}

fn event_bytes(events: &[(usize, u8, usize)]) -> Option<std::ops::Range<usize>> {
    let start = events.first()?.0;
    let end = start.checked_add(events.len().checked_mul(2)?)?;
    events
        .iter()
        .enumerate()
        .all(|(i, &(offset, mask, id))| mask == 1 && offset == start + i * 2 && id == i)
        .then_some(start..end)
}

fn counter_bytes(triggers: &[CountedTrigger]) -> Option<std::ops::Range<usize>> {
    // A range comparison pays for larger scans of adjacent counters.
    // Allow a four-state mask and one word of padding per counter.
    if triggers.len() < 8 {
        return None;
    }
    let start = triggers.iter().map(|t| t.offset).min()?;
    let end = triggers.iter().map(|t| t.offset).max()?.checked_add(4)?;
    (end - start <= triggers.len().checked_mul(12)?).then_some(start..end)
}

// The runtime looks up the last counted signal at an offset, whereas a
// wait binds to the first exact signal, including width, planes and shape.
// Reuse the runtime table during binding and index only displaced entries.
struct WaitCounters<'a> {
    counted: &'a [CountedDomainRefs],
    by_offset: FxHashMap<usize, usize>,
    shadowed: FxHashMap<SignalSlot, usize>,
}

impl<'a> WaitCounters<'a> {
    fn new(counted: &'a [CountedDomainRefs]) -> Self {
        let mut by_offset = FxHashMap::default();
        by_offset.reserve(counted.len());
        let mut shadowed = FxHashMap::default();
        for (index, c) in counted.iter().enumerate() {
            if let Some(previous) = by_offset.insert(c.refs.signal.offset, index) {
                shadowed
                    .entry(counted[previous].refs.signal)
                    .or_insert(previous);
            }
        }
        Self {
            counted,
            by_offset,
            shadowed,
        }
    }
    fn get(&self, signal: SignalSlot) -> Option<&'a CountedRefs> {
        let &index = self
            .shadowed
            .get(&signal)
            .or_else(|| self.by_offset.get(&signal.offset))?;
        let refs = &self.counted[index].refs;
        (refs.signal == signal).then_some(refs)
    }
}

impl<B: SimBackend> ResolvedSchedule<B> {
    pub fn resolve(backend: &B, model: &ScheduleModel<AbsoluteAddr>) -> Self {
        let num_events = backend.num_events();
        let events = &model.events;
        let topo_signals: Vec<(SignalSlot, usize)> = events
            .ordered_events
            .iter()
            .map(|addr| {
                let signal = backend.resolve_signal(addr);
                let id = backend
                    .resolve_event_opt(addr)
                    .map(|ev| ev.id())
                    .unwrap_or(usize::MAX);
                (signal, id)
            })
            .collect();

        let mut domain_kinds = vec![None; num_events];
        for (_, id) in topo_signals.iter().copied() {
            if id != usize::MAX {
                let addr = backend.id_to_addr_slice()[id];
                domain_kinds[id] = model.kind(&addr);
            }
        }

        let mut event_info = vec![
            EventInfo {
                canonical_id: usize::MAX,
                is_cascaded: false,
                may_halt: false,
                eval_ff_event: None,
                eval_only_event: None,
                apply_event: None,
            };
            num_events
        ];
        for (id, info) in event_info.iter_mut().enumerate() {
            let addr = backend.id_to_addr_slice()[id];
            let canonical = events.canonical(addr);
            let is_cascaded = events.cascaded_events.contains(&canonical);
            let may_halt = model.halt_domains.contains(&canonical);

            if let Some(domain) = EventDomain::resolve(backend, &canonical) {
                *info = EventInfo {
                    canonical_id: domain.eval_apply.id(),
                    is_cascaded,
                    may_halt,
                    eval_ff_event: Some(domain.eval_apply),
                    eval_only_event: domain.eval_only,
                    apply_event: domain.apply,
                };
            }
        }

        let mut signal_to_ids: FxHashMap<SignalSlot, Vec<usize>> = FxHashMap::default();
        let mut signal_index_by_id = vec![usize::MAX; num_events];
        for (index, (signal, id)) in topo_signals.iter().copied().enumerate() {
            if id == usize::MAX {
                continue;
            }
            signal_to_ids.entry(signal).or_default().push(id);
            signal_index_by_id[id] = index;
        }

        let resolve = |addr: &AbsoluteAddr| backend.resolve_signal(addr);
        let counted: Vec<CountedDomainRefs> = model
            .counted
            .iter()
            .map(|counted| CountedDomainRefs {
                refs: counted_refs(backend, counted),
                domains: counted
                    .domains
                    .iter()
                    .filter_map(|(event, kind)| {
                        counted.counter(*kind)?;
                        Some((backend.resolve_event_opt(event)?.id(), *kind))
                    })
                    .collect(),
            })
            .collect();
        let wait_counters = WaitCounters::new(&counted);
        let gate_refs = |gate: &celox_design::WaitGate<AbsoluteAddr>| GateRefs {
            signal: resolve(&gate.signal),
            at_write: gate.at_write,
            counters: gate.counters.map(|counters| GateCounterRefs {
                gated: resolve(&counters.gated),
                all: resolve(&counters.all),
            }),
        };
        let mut gated_writes: FxHashMap<usize, Vec<GatedWriteRefs>> = FxHashMap::default();
        for term in model
            .processes
            .iter()
            .flat_map(|process| process.waits.iter().flatten())
        {
            let Some(gate) = term.gate.as_ref().map(gate_refs) else {
                continue;
            };
            if let Some(counters) = gate.counters {
                gated_writes
                    .entry(resolve(&term.signal).offset)
                    .or_default()
                    .push(GatedWriteRefs {
                        signal: resolve(&term.signal),
                        kind: term.kind,
                        gate: gate.signal,
                        counters,
                    });
            }
        }
        let wait_gates: Vec<Vec<Vec<Option<GateRefs>>>> = if model
            .processes
            .iter()
            .flat_map(|process| process.waits.iter().flatten())
            .any(|term| term.gate.is_some())
        {
            model
                .processes
                .iter()
                .map(|process| {
                    process
                        .waits
                        .iter()
                        .map(|terms| {
                            if terms.iter().all(|term| term.gate.is_none()) {
                                return Vec::new();
                            }
                            terms
                                .iter()
                                .map(|term| term.gate.as_ref().map(gate_refs))
                                .collect()
                        })
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut block_owners = FxHashMap::default();
        let processes: Vec<std::sync::Arc<ProcessRefs>> = model
            .processes
            .iter()
            .map(|process| ProcessRefs {
                frame: process
                    .frame
                    .clone()
                    .map(|frame| frame.map(|id| resolve(&id))),
                kind: process.slots.kind,
                program: process.slots.program.as_ref().map(resolve),
                assertion: process.slots.assertion,
                resume: resolve(&process.slots.resume),
                starts_with_event_wait: process
                    .frame
                    .as_ref()
                    .map_or(process.slots.requires_timed_simulation, |frame| {
                        frame.starts_with_event_wait
                    }),
                status: resolve(&process.slots.status),
                delay: resolve(&process.slots.delay),
                call_top: process.slots.call_top.as_ref().map(resolve),
                deadline: process.slots.deadline.as_ref().map(resolve),
                wait_sites: process
                    .waits
                    .iter()
                    .map(|terms| {
                        terms
                            .iter()
                            .map(|term| {
                                let signal = resolve(&term.signal);
                                TermRefs {
                                    sampled: term.sampled,
                                    combinational: term.combinational,
                                    named: term.named,
                                    signal,
                                    kind: term.kind,
                                    counter: if term.named {
                                        None
                                    } else {
                                        wait_counters
                                            .get(signal)
                                            .and_then(|refs| refs.counter(term.kind))
                                    },
                                    driven: term.driven
                                        || process.frame.as_ref().is_some_and(|frame| {
                                            frame
                                                .event_probes
                                                .iter()
                                                .any(|probe| probe.result == term.signal)
                                        }),
                                }
                            })
                            .collect()
                    })
                    .collect(),
                host_requests: process
                    .host_requests
                    .iter()
                    .map(|site| {
                        // The counter's instance survives a hierarchical
                        // call. Its address in this backend is only a key
                        // for looking up a backend-independent declaration.
                        if site.kind == HostRequestKind::Process
                            && matches!(
                                ProcessOp::from_code(site.operation & 0xff),
                                Some(ProcessOp::WatchBlock | ProcessOp::DisableBlock)
                            )
                        {
                            for (index, arg) in site.args.iter().enumerate() {
                                let declaration =
                                    site.strings.get(index).and_then(|s| s.parse::<u64>().ok());
                                let key = (site.process.index(), resolve(&arg.id));
                                let owner = (arg.id.instance_id, declaration);
                                let prior = block_owners.insert(key, owner);
                                debug_assert!(prior.is_none_or(|old| old == owner));
                            }
                        }
                        site.map(|id| resolve(&id))
                    })
                    .collect(),
                nba_sites: process
                    .nbas
                    .iter()
                    .map(|site| NbaSiteRefs {
                        delay: site.delay,
                        delay_slot: site.delay_slot.as_ref().map(resolve),
                        string_index: site.string_index.as_ref().map(resolve),
                        target: resolve(&site.target),
                        lsb: site.lsb,
                        width: site.width,
                        value: resolve(&site.value),
                        position: site
                            .position
                            .map(|position| position.map(|id| resolve(&id))),
                        pending: site.pending.as_ref().map(resolve),
                        unit: site.unit,
                        re_nba: site.re_nba,
                    })
                    .collect(),
            })
            .map(std::sync::Arc::new)
            .collect();

        // Gates and expression probes can read signals other than the
        // term itself. Keep their full, ordered evaluation.
        // Even a single word of waiters can be scanned many times
        // between edges. Index shared signals once for modest process
        // counts, keeping tiny testbenches on the short sequential scan.
        let waits_by_offset = (processes.len() >= 8
            && wait_gates.is_empty()
            && processes.iter().all(|p| {
                p.frame.as_ref().is_none_or(|frame| {
                    frame.event_probes.is_empty()
                        && p.wait_sites.iter().flatten().all(|term| {
                            !frame.locals.contains(&term.signal)
                                && !frame.private.contains(&term.signal)
                        })
                })
            }))
        .then(|| {
            let mut index = FxHashMap::<usize, Vec<usize>>::default();
            for (id, process) in processes.iter().enumerate() {
                for term in process.wait_sites.iter().flatten() {
                    let users = index.entry(term.signal.offset).or_default();
                    if users.last() != Some(&id) {
                        users.push(id);
                    }
                }
            }
            index
        });

        let mut wait_listeners = Vec::new();
        let mut process_events = Vec::new();
        let mut event_sources = None;
        if let Some(index) = &waits_by_offset {
            // An array or wider overlapping view can write a scalar
            // source in the middle of its range. Index both bytes of a
            // four-state source and retain all aliases at each offset.
            let mut sources = Vec::new();
            for (position, (signal, _)) in topo_signals.iter().enumerate() {
                sources.push((signal.offset, position));
                if backend.layout().four_state && signal.is_4state {
                    sources.push((signal.offset + 1, position));
                }
            }
            sources.sort_unstable();
            let sources = EventSources(sources);
            for (id, process) in processes.iter().enumerate() {
                let writes = backend.process_active_writes(id);
                let events = writes.as_ref().map(|writes| {
                    let mut events = Vec::new();
                    let private = process
                        .frame
                        .iter()
                        .flat_map(|frame| frame.private.iter().chain(&frame.locals));
                    for signal in writes.iter().chain(private) {
                        for index in sources.overlapping(*signal, backend.layout().four_state) {
                            events.push(index);
                        }
                    }
                    events.sort_unstable();
                    events.dedup();
                    events
                });
                process_events.push(events);
                let listeners = writes.map(|writes| {
                    let mut readers = Vec::new();
                    for signal in &writes {
                        if let Some(ids) = index.get(&signal.offset) {
                            readers.extend_from_slice(ids);
                        }
                    }
                    readers.sort_unstable();
                    readers.dedup();
                    readers
                        .into_iter()
                        .map(|process| {
                            let terms = match processes[process].wait_sites.as_slice() {
                                [terms] if terms.len() <= 64 => {
                                    terms.iter().enumerate().fold(0u64, |mask, (i, term)| {
                                        if writes.iter().any(|w| w.offset == term.signal.offset) {
                                            mask | 1u64 << i
                                        } else {
                                            mask
                                        }
                                    })
                                }
                                _ => u64::MAX,
                            };
                            WaitListener { process, terms }
                        })
                        .collect()
                });
                wait_listeners.push(listeners);
            }
            event_sources = Some(sources);
        }

        let combinational_derived = if events.combinational_derived.is_empty() {
            Vec::new()
        } else {
            backend
                .id_to_addr_slice()
                .iter()
                .map(|address| {
                    events
                        .combinational_derived
                        .get(&events.canonical(*address))
                        .into_iter()
                        .flatten()
                        .filter_map(|derived| backend.resolve_event_opt(&derived.clock))
                        .map(|event| event.id())
                        .collect()
                })
                .collect()
        };

        let mut active_commits = bit_set::BitSet::new();
        for address in &model.active_commits {
            if let Some(event) = backend.resolve_event_opt(address) {
                active_commits.insert(event.id());
            }
        }

        let counted_by_offset = wait_counters.by_offset;
        let counted_triggers: Vec<_> = counted
            .iter()
            .enumerate()
            .flat_map(|(index, counted)| {
                counted
                    .domains
                    .iter()
                    .map(move |&(id, kind)| CountedTrigger {
                        offset: counted
                            .refs
                            .counter(kind)
                            .expect("resolved counted domain")
                            .offset,
                        id,
                        seen: (index, crate::timing::kind_index(kind)),
                    })
            })
            .collect();
        let mut probes_by_offset: FxHashMap<usize, Vec<ProbeRefs>> = FxHashMap::default();
        for (source, counter) in &model.probes {
            let probe = ProbeRefs {
                lsb: source.access.lsb,
                msb: source.access.msb,
                counter: resolve(counter),
            };
            let probes = probes_by_offset
                .entry(resolve(&source.id).offset)
                .or_default();
            if !probes.contains(&probe) {
                probes.push(probe);
            }
        }
        let scalar_events: Option<Vec<_>> = topo_signals
            .iter()
            .map(|(signal, id)| {
                (signal.width == 1 && signal.array_layout.is_none()).then_some((
                    signal.offset,
                    u8::from(backend.layout().four_state && signal.is_4state),
                    *id,
                ))
            })
            .collect();
        Self {
            event_bytes: scalar_events.as_deref().and_then(event_bytes),
            scalar_events,
            topo_signals,
            domain_kinds,
            event_info,
            signal_to_ids,
            signal_index_by_id,
            flagged_processes: if model.has_pending_nba_sites {
                flagged_processes(processes.iter().map(|p| p.nba_sites.as_slice()))
            } else {
                Vec::new()
            },
            program_processes: processes
                .iter()
                .enumerate()
                .filter(|(_, process)| {
                    process.kind == celox_design::ProcessKind::Regular && process.program.is_some()
                })
                .map(|(index, _)| index)
                .collect(),
            rearm: (0..processes.len())
                .map(|i| {
                    if backend.process_rearms_first_wait(i) {
                        Rearm::FirstWait
                    } else if backend.process_rearms_after_initial_delay(i) {
                        Rearm::AfterInitialDelay
                    } else {
                        Rearm::Dynamic
                    }
                })
                .collect(),
            processes,
            block_owners,
            waits_by_offset,
            wait_listeners,
            process_events,
            event_sources,
            wait_gates,
            gated_writes,
            counted,
            counted_by_offset,
            counter_bytes: counter_bytes(&counted_triggers),
            counted_triggers,
            probes_by_offset,
            has_named_waits: model
                .processes
                .iter()
                .flat_map(|process| process.waits.iter().flatten())
                .any(|term| term.named),
            combinational_derived,
            has_combinational_events: model.has_combinational_events,
            timed: model.timed,
            active_commits,
            time_slots: model.time_slots.iter().map(resolve).collect(),
            sample_shadows: model
                .sample_shadows
                .iter()
                .map(|(variable, copy)| (resolve(variable), resolve(copy)))
                .collect(),
            refreshes_sample_shadows: model.scheduler.as_ref().is_some_and(|scheduler| {
                scheduler.refreshes_sample_shadows && scheduler.unit.is_some()
            }),
            scheduler: model.scheduler.as_ref().and_then(|scheduler| {
                let slots = &scheduler.slots;
                let mut refs = SchedulerRefs {
                    unit: scheduler.unit?,
                    limit: resolve(&slots.limit),
                    now: resolve(&slots.now),
                    next: resolve(&slots.next),
                    exit: resolve(&slots.exit),
                    exit_arg: resolve(&slots.exit_arg),
                    finish: resolve(&slots.finish),
                    dirty: resolve(&slots.dirty),
                    count: resolve(&slots.count),
                    budget: resolve(&slots.budget),
                    runtime_events: resolve(&slots.events),
                    current: resolve(&slots.current),
                    levels: resolve(&slots.levels),
                    unknown_levels: resolve(&slots.unknown_levels),
                    ready: resolve(&slots.ready),
                    wake: (0..scheduler.fallback.len())
                        .map(|index| {
                            scheduler.fallback[index].is_none().then(|| {
                                (resolve(&slots.wake[index]), resolve(&slots.waiting[index]))
                            })
                        })
                        .collect(),
                    waits: (0..scheduler.fallback.len())
                        .map(|index| {
                            let process = &model.processes[index];
                            if scheduler.fallback[index].is_some() || process.waits.is_empty() {
                                return None;
                            }
                            let site_terms = process
                                .compact_wait_terms(|signal| resolve(&signal).width)
                                .map(|(_, sites)| sites)
                                .unwrap_or_else(|| vec![0; process.waits.len()]);
                            Some((
                                resolve(&slots.waiting[index]),
                                resolve(&slots.baseline[index]),
                                site_terms,
                            ))
                        })
                        .collect(),
                    raw_waits: (0..scheduler.fallback.len())
                        .map(|index| {
                            if scheduler.fallback[index].is_some() {
                                return None;
                            }
                            let process = &model.processes[index];
                            if process
                                .compact_wait_terms(|signal| resolve(&signal).width)
                                .is_some()
                            {
                                return None;
                            }
                            process
                                .waits
                                .iter()
                                .map(|terms| {
                                    let dimensions = terms
                                        .iter()
                                        .map(|term| {
                                            let signal = resolve(&term.signal);
                                            (
                                                signal.width,
                                                backend.layout().four_state && signal.is_4state,
                                                model.counted.iter().any(|counted| {
                                                    counted.signal == term.signal
                                                        && counted.counter(term.kind).is_some()
                                                }),
                                                term.gate
                                                    .is_some_and(|gate| gate.counters.is_some()),
                                            )
                                        })
                                        .collect::<Vec<_>>();
                                    celox_design::schedule::CompiledWaitLayout::with_gate_counters(
                                        &dimensions,
                                    )
                                })
                                .collect()
                        })
                        .collect(),
                    ordinals: {
                        let mut next = 0;
                        scheduler
                            .fallback
                            .iter()
                            .map(|fallback| {
                                fallback.is_none().then(|| {
                                    next += 1;
                                    next - 1
                                })
                            })
                            .collect()
                    },
                    wait_kernels: (0..scheduler.fallback.len())
                        .filter(|&index| {
                            scheduler.fallback[index].is_none()
                                && !model.processes[index].waits.is_empty()
                        })
                        .count(),
                    events: scheduler
                        .events
                        .iter()
                        .map(|event| backend.resolve_event_opt(event).map(|event| event.id()))
                        .collect::<Option<_>>()?,
                    kernel_events: (0..scheduler.fallback.len())
                        .map(|index| {
                            EventMask::of(
                                scheduler
                                    .kernel_events
                                    .get(index)
                                    .into_iter()
                                    .flatten()
                                    .copied(),
                            )
                        })
                        .collect(),
                    domain_waits: scheduler.domain_waits.clone(),
                    clock_events: scheduler
                        .clocks
                        .iter()
                        .map(|clock| {
                            let bit = scheduler.events.iter().position(|event| event == clock)?;
                            Some(EventMask::of([bit]))
                        })
                        .collect::<Option<_>>()?,
                    clocks: scheduler
                        .clocks
                        .iter()
                        .map(|clock| {
                            let event = backend.resolve_event_opt(clock)?;
                            Some((event.id(), resolve(clock)))
                        })
                        .collect::<Option<_>>()?,
                    clock_next: resolve(&slots.clock_next),
                    clock_period: resolve(&slots.clock_period),
                    clock_value: resolve(&slots.clock_value),
                    clock_armed: resolve(&slots.clock_armed),
                    derived_events: EventMask::default(),
                };
                // What no kernel and no clock writes itself derives from them.
                let all = EventMask::of(0..refs.events.len());
                let driven = refs
                    .kernel_events
                    .iter()
                    .chain(&refs.clock_events)
                    .fold(EventMask::default(), |mask, bits| mask.union(bits));
                refs.derived_events = all.difference(&driven);
                Some(refs)
            }),
            kernel_fallback: model
                .scheduler
                .as_ref()
                .map(|scheduler| scheduler.fallback.clone())
                .unwrap_or_default(),
        }
    }
}

/// A counter that triggers a domain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CountedTrigger {
    pub offset: usize,
    pub id: usize,
    /// The index of the counted signal and of the counter kind.
    pub seen: (usize, usize),
}

fn counted_refs<B: SimBackend>(
    backend: &B,
    counted: &celox_design::schedule::CountedModel<AbsoluteAddr>,
) -> CountedRefs {
    let resolve = |addr: &AbsoluteAddr| backend.resolve_signal(addr);
    CountedRefs {
        signal: resolve(&counted.signal),
        changes: counted.changes.as_ref().map(resolve),
        rises: counted.rises.as_ref().map(resolve),
        falls: counted.falls.as_ref().map(resolve),
    }
}

/// Host writes a timed simulation of a design observes one at a time: those
/// of counted signals and of signals a wait watches.
pub fn host_watch<B: SimBackend>(backend: &B, model: &ScheduleModel<AbsoluteAddr>) -> HostWatch {
    let mut gated: FxHashMap<usize, Vec<GatedWriteRefs>> = FxHashMap::default();
    for term in model
        .processes
        .iter()
        .flat_map(|process| process.waits.iter().flatten())
    {
        let Some(gate) = &term.gate else {
            continue;
        };
        if let Some(counters) = gate.counters {
            gated
                .entry(backend.resolve_signal(&term.signal).offset)
                .or_default()
                .push(GatedWriteRefs {
                    signal: backend.resolve_signal(&term.signal),
                    kind: term.kind,
                    gate: backend.resolve_signal(&gate.signal),
                    counters: GateCounterRefs {
                        gated: backend.resolve_signal(&counters.gated),
                        all: backend.resolve_signal(&counters.all),
                    },
                });
        }
    }
    HostWatch::new(
        model
            .counted
            .iter()
            .map(|counted| counted_refs(backend, counted)),
        model
            .waited
            .iter()
            .map(|signal| backend.resolve_signal(signal).offset)
            .collect::<FxHashSet<usize>>(),
    )
    .with_gated(gated)
}

// Keep one index per owner, including fused flip-flops whose flags can
// be set without running a process. The flags themselves are live state.
fn flagged_processes<'a>(sites: impl Iterator<Item = &'a [NbaSiteRefs]>) -> Vec<usize> {
    sites
        .enumerate()
        .filter_map(|(id, group)| group.iter().any(|s| s.pending.is_some()).then_some(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_nbas_keep_fused_writers_and_skip_queue_only_processes() {
        let slot = SignalSlot {
            offset: 0,
            width: 1,
            is_4state: false,
            array_layout: None,
        };
        let queued = NbaSiteRefs {
            delay: 0,
            delay_slot: None,
            string_index: None,
            target: slot,
            lsb: 0,
            width: 1,
            value: slot,
            position: None,
            pending: None,
            unit: false,
            re_nba: false,
        };
        let staged = NbaSiteRefs {
            pending: Some(slot),
            ..queued
        };
        let fused = NbaSiteRefs {
            unit: true,
            ..staged
        };
        let reactive = NbaSiteRefs {
            re_nba: true,
            ..staged
        };
        let sites: &[&[NbaSiteRefs]] = &[
            &[],
            &[queued, fused],
            &[queued],
            &[staged, staged],
            &[],
            &[reactive],
        ];
        assert_eq!(flagged_processes(sites.iter().copied()), [1, 3, 5]);
    }

    #[test]
    fn wait_counter_index_keeps_the_first_exact_signal_and_last_offset() {
        let bit = |offset| SignalSlot {
            offset,
            width: 1,
            is_4state: false,
            array_layout: None,
        };
        let packed = SignalSlot { width: 4, ..bit(0) };
        let logic = SignalSlot {
            is_4state: true,
            ..bit(0)
        };
        let signals = [bit(8), bit(0), packed, bit(0), logic, packed, bit(16)];
        for n in 0..=signals.len() {
            let counted: Vec<_> = signals[..n]
                .iter()
                .enumerate()
                .map(|(i, &signal)| CountedDomainRefs {
                    refs: CountedRefs {
                        signal,
                        changes: (i != 1).then_some(bit(100 + i)),
                        rises: Some(bit(200 + i)),
                        falls: None,
                    },
                    domains: Vec::new(),
                })
                .collect();
            let index = WaitCounters::new(&counted);
            assert_eq!(index.shadowed.is_empty(), n < 3);
            for signal in signals.into_iter().chain([
                bit(77),
                SignalSlot { width: 7, ..bit(0) },
                SignalSlot {
                    is_4state: true,
                    ..bit(8)
                },
            ]) {
                let first = counted
                    .iter()
                    .find(|c| c.refs.signal == signal)
                    .map(|c| &c.refs);
                assert_eq!(index.get(signal), first, "signal {signal:?} in {n} records");
                assert_eq!(
                    index.by_offset.get(&signal.offset).copied(),
                    counted
                        .iter()
                        .rposition(|c| c.refs.signal.offset == signal.offset)
                );
            }
        }
    }

    #[test]
    fn counter_range_covers_unaligned_and_aliased_words_but_skips_sparse_scans() {
        let mut triggers = [5, 45, 29, 29, 13, 21, 37, 53].map(|offset| super::CountedTrigger {
            offset,
            id: 0,
            seen: (0, 0),
        });
        assert_eq!(super::counter_bytes(&triggers[..7]), None);
        assert_eq!(super::counter_bytes(&triggers), Some(5..57));
        triggers[1].offset = 101;
        assert_eq!(super::counter_bytes(&triggers), None);
        triggers[1].offset = usize::MAX;
        assert_eq!(super::counter_bytes(&triggers), None);
    }

    #[test]
    fn event_bytes_require_distinct_pairs_in_baseline_order() {
        assert_eq!(super::event_bytes(&[]), None);
        assert_eq!(super::event_bytes(&[(3, 1, 0), (5, 1, 1)]), Some(3..7));
        for other in [
            (3, 1, 1),
            (4, 1, 1),
            (6, 1, 1),
            (5, 0, 1),
            (5, 1, 0),
            (5, 1, usize::MAX),
        ] {
            assert_eq!(super::event_bytes(&[(3, 1, 0), other]), None);
        }
    }

    #[test]
    fn event_source_ranges_include_aliases_and_both_array_planes() {
        let sources = EventSources(vec![(3, 0), (10, 1), (10, 2), (19, 3), (20, 4)]);
        let target = SignalSlot {
            offset: 4,
            width: 12,
            is_4state: true,
            array_layout: Some(crate::SignalArrayLayout {
                element_count: 4,
                element_width: 3,
                element_stride: 2,
                plane_size: 8,
            }),
        };
        assert!(sources.overlapping(target, false).eq([1, 2]));
        assert!(sources.overlapping(target, true).eq([1, 2, 3]));
        let packed = SignalSlot {
            array_layout: None,
            ..target
        };
        assert!(sources.overlapping(packed, true).next().is_none());
    }
}
