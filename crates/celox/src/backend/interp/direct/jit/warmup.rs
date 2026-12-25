//! Prepare clock pairs before the full scheduler, or prepare clock and
//! process entries once a sparse plan is live. The simulation thread owns admission, including
//! the code budget, slot bounds and pairing of sample with publication.
use super::*;
use std::time::{Duration, Instant};

// Keep speculation small relative to the 64 MiB hotspot cache. Stop
// before a large number of tiny domains can delay demand compilation.
const MAX_DOMAINS: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROCESSES: usize = 2048;
// A reset loop can issue many writes on its first wake. These entries
// use the general emitter, so cap both their count and body length.
const MAX_LOOPS: usize = 4;
const MAX_ACTIONS: usize = 32;

#[derive(Default)]
enum Slot<const N: usize> {
    #[default]
    Cold,
    Prepared(Option<Box<[HotspotCode; N]>>, Duration),
    Claimed,
}

#[expect(
    clippy::disallowed_types,
    reason = "the JIT worker and simulation thread exchange ownership of each unpublished entry"
)]
type SharedSlot<const N: usize> = std::sync::Mutex<Slot<N>>;

#[derive(Clone, Default)]
pub(super) struct Entries {
    pub(super) edges: Slots<2>,
    pub(super) processes: Slots<1>,
    // Staged writes return a site mask, never a process continuation.
    pub(super) staged: Slots<1>,
}

#[derive(Clone, Default)]
pub(super) struct Slots<const N: usize>(Arc<[SharedSlot<N>]>);

impl<const N: usize> Slots<N> {
    fn new(count: usize) -> Self {
        Self((0..count).map(|_| SharedSlot::default()).collect())
    }

    fn prepare(
        slot: &SharedSlot<N>,
        bytes: &mut usize,
        compile: impl FnOnce() -> Option<[HotspotCode; N]>,
    ) {
        if !matches!(*slot.lock().unwrap(), Slot::Cold) {
            return;
        }
        let start = Instant::now();
        let code = compile();
        let elapsed = start.elapsed();
        if let Some(group) = &code {
            for member in group {
                *bytes = bytes.saturating_add(member.code_size);
            }
            if *bytes > MAX_BYTES {
                return;
            }
        }
        let mut next = slot.lock().unwrap();
        if matches!(*next, Slot::Cold) {
            *next = Slot::Prepared(code.map(Box::new), elapsed);
        }
    }

    pub(super) fn admit(
        &self,
        id: usize,
        runtime: &mut HotspotRuntime,
        size: usize,
        compile: impl FnOnce() -> Option<[HotspotCode; N]>,
    ) -> Option<[Arc<HotspotCode>; N]> {
        // Never hold the lock across compilation. If demand catches up,
        // the worker discards its result and moves on to the next entry.
        if let Some(slot) = self.0.get(id)
            && let Slot::Prepared(code, elapsed) =
                std::mem::replace(&mut *slot.lock().unwrap(), Slot::Claimed)
        {
            return runtime.admit_scalars(size, code.map(|group| *group), elapsed);
        }
        runtime.compile_scalars(size, compile)
    }
}

// A transition never leaves a sample outstanding. A split sample or
// publication must still use the domain's ordinary queue and private slots.
#[derive(Default)]
enum Transition {
    #[default]
    Waiting,
    Unavailable,
    Ready([Arc<HotspotCode>; 2]),
}

pub(in crate::backend::interp::direct) struct Transitions {
    pending: Slots<2>,
    entries: Vec<Transition>,
}

impl Transitions {
    pub(super) fn run(
        &mut self,
        key: EntryKey,
        runtime: &mut HotspotRuntime,
        memory: &mut MemoryImage,
    ) -> Option<Exec> {
        let EntryKey::EvalApply(id) = key else {
            return None;
        };
        let size = memory.len_words() * 8;
        let entry = &mut self.entries[id];
        if matches!(entry, Transition::Waiting) {
            let mut slot = self.pending.0[id].try_lock().ok()?;
            if !matches!(*slot, Slot::Prepared(..)) {
                return None;
            }
            let Slot::Prepared(code, time) = std::mem::replace(&mut *slot, Slot::Claimed) else {
                unreachable!()
            };
            drop(slot);
            *entry = match runtime.admit_scalars(size, code.map(|pair| *pair), time) {
                Some(pair) => Transition::Ready(pair),
                None => Transition::Unavailable,
            };
        }
        let Transition::Ready([sample, publish]) = entry else {
            return None;
        };
        runtime.run_cached_group(size, 2);
        Some(
            sample
                .run(memory.as_mut_slice())
                .and_then(|()| publish.run(memory.as_mut_slice())),
        )
    }
}

pub(super) struct Inputs {
    pub(super) entries: Entries,
    drivers: Option<comb_cache::DriverBatch>,
    signals: Arc<Vec<SignalSlot>>,
    masks: Vec<Vec<usize>>,
    size: usize,
}

impl Inputs {
    pub(super) fn new(
        program: &mut Program,
        shadows: &[Vec<AbsoluteAddr>],
        size: usize,
    ) -> Option<Self> {
        let sparse = program.comb_warmup != 0;
        let count = program.domains.len().min(MAX_DOMAINS);
        // Keep short runs cheap. On the path to the full scheduler,
        // only speculate for a small set of clocks with substantial
        // sampled work. The sparse worker has its own demand policy.
        if !sparse && (program.domains.len() > 16 || !shadows.iter().any(|body| body.len() >= 64)) {
            return None;
        }
        let edges = Slots::new(count);
        let processes = if sparse {
            program.kernels.len().min(MAX_PROCESSES)
        } else {
            0
        };
        let staged = program.kernels[..processes]
            .iter()
            .rposition(|k| !k.nonblocking.is_empty())
            .map_or(0, |i| i + 1);
        if !sparse {
            program.transitions = Some(Box::new(Transitions {
                pending: edges.clone(),
                entries: (0..count).map(|_| Transition::default()).collect(),
            }));
        }
        Some(Self {
            drivers: if sparse {
                None
            } else {
                program.cache.warm_schedule(size / 8, &program.feedback)
            },
            entries: Entries {
                edges,
                processes: Slots::new(processes),
                staged: Slots::new(staged),
            },
            signals: program.signals.clone(),
            masks: (0..count)
                .map(|i| {
                    if sparse {
                        program.cache.masks(i).to_vec()
                    } else {
                        Vec::new()
                    }
                })
                .collect(),
            size,
        })
    }

    pub(super) fn prepare(
        self,
        job: &Job,
        layout: &MemoryLayout,
        cancel: &crate::backend::compile_cancel::CompileCancel,
        options: &SimulatorOptions,
    ) {
        let mut bytes = 0;
        let schema = &job.runtime.runtime_schema;
        let processes = self.entries.processes.0.iter().zip(job.kernels.iter());
        let mut remaining = MAX_LOOPS;
        for (id, (slot, kernel)) in processes.clone().enumerate() {
            if bytes >= MAX_BYTES || remaining == 0 || cancel.is_cancelled() {
                break;
            }
            let actions = &kernel.process.actions;
            if actions.len() > MAX_ACTIONS
                || !kernel.nba_loop()
                || !actions
                    .iter()
                    .enumerate()
                    .any(|(pc, a)| matches!(a,Action::Jump(to) if *to<=pc))
            {
                continue;
            }
            remaining -= 1;
            Slots::prepare(slot, &mut bytes, || {
                // A service-free entry uses the same resume positions and
                // loop budget as a demand-compiled process. Keep all service
                // tables and continuations on their ordinary demand path.
                let unit = job.compiler(layout).process(
                    id,
                    &job.kernels,
                    &schema.processes[id],
                    schema,
                )?;
                Some([HotspotCode::compile(&[unit], layout, options, cancel).ok()?])
            });
        }

        for (id, slot) in self.entries.edges.0.iter().enumerate() {
            if bytes >= MAX_BYTES || cancel.is_cancelled() {
                break;
            }
            let Some(slots) = job.source.shadows.get(id) else {
                continue;
            };
            if !slots.is_empty() {
                Slots::prepare(slot, &mut bytes, || {
                    driver::edge(
                        &self.signals,
                        &job.observer,
                        &job.domains[id],
                        &self.masks[id],
                        slots,
                        layout,
                        self.size,
                    )
                });
            }
        }
        if let Some(drivers) = self.drivers {
            drivers.compile(
                &self.signals,
                &job.observer,
                &job.comb,
                MAX_BYTES.saturating_sub(bytes),
                cancel,
            );
        }
        // Reuse the worker once the clock entries are ready. Processes
        // use the same speculation budget and are charged only at demand.
        // Initial execution can claim successive process IDs while
        // this worker is still preparing them. Approach from the other
        // end so the two threads do not keep compiling the same bodies.
        for (slot, kernel) in processes.rev() {
            if bytes >= MAX_BYTES || cancel.is_cancelled() {
                break;
            }
            // Assertions have a distinct emitter and a resume marker.
            // Leave that decision to the scheduler on first use.
            if kernel.process.assertion {
                continue;
            }
            Slots::prepare(slot, &mut bytes, || {
                Some([driver::process(
                    kernel,
                    &self.signals,
                    &job.observer,
                    self.size,
                )?])
            });
        }
        // Prepare short, single-wait NBA bodies with the remaining budget.
        // Only the simulator can check the wait position and admit the code.
        for (slot, kernel) in self.entries.staged.0.iter().zip(job.kernels.iter()) {
            if bytes >= MAX_BYTES || cancel.is_cancelled() {
                break;
            }
            if !kernel.nonblocking.is_empty() && kernel.process.actions.len() <= MAX_ACTIONS {
                Slots::prepare(slot, &mut bytes, || {
                    Some([driver::staged(
                        kernel,
                        &self.signals,
                        &job.observer,
                        self.size,
                    )?])
                });
            }
        }
    }
}

#[cfg(test)]
impl InterpBackend {
    pub(in crate::backend) fn has_prepared_staged_entry(&self) -> bool {
        let Some(Compilation::Ready(units)) = self.direct_units.as_deref() else {
            return false;
        };
        units.sparse.as_ref().is_some_and(|sparse| {
            sparse
                .warmup
                .staged
                .0
                .iter()
                .any(|slot| matches!(*slot.lock().unwrap(), Slot::Prepared(Some(_), _)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::native::scalar_driver::block::Step;
    use crate::backend::native::scalar_driver::{Operation, Output};

    const SIZE: usize = 4096;
    fn code() -> HotspotCode {
        HotspotCode::scalar_block(
            &[Step::Write(
                vec![Operation::Constant(1, 0)],
                Output {
                    offset: 2048,
                    width: 1,
                    four_state: false,
                    changes: None,
                    rises: None,
                    falls: None,
                },
            )],
            SIZE,
        )
        .unwrap()
    }

    #[test]
    fn direct_sparse_warmup_rechecks_ownership_after_preparing_a_process() {
        let sim = crate::SimulatorBuilder::<crate::Simulator>::new(
            "module Top (a: input logic, q: output logic) { assign q = a; }",
            "Top",
        )
        .build_interpreter()
        .unwrap();
        let mut runtime =
            HotspotRuntime::new(sim.backend.layout(), &SimulatorOptions::default()).unwrap();
        let size = SIZE;
        let processes = Slots::<1>::new(4);
        let mut bytes = 0;
        Slots::prepare(&processes.0[0], &mut bytes, || Some([code()]));
        assert!(bytes > 0);
        assert!(
            processes
                .admit(0, &mut runtime, size, || unreachable!())
                .is_some()
        );
        assert_eq!(runtime.stats().compiled_entries, 1);
        // The worker can race with a claim on another thread. Check that a
        // late result cannot replace a slot the simulator already claimed.
        Slots::prepare(&processes.0[1], &mut bytes, || {
            assert!(processes.admit(1, &mut runtime, size, || None).is_none());
            Some([code()])
        });
        assert!(matches!(*processes.0[1].lock().unwrap(), Slot::Claimed));
        Slots::prepare(&processes.0[2], &mut bytes, || None);
        assert!(
            processes
                .admit(2, &mut runtime, size, || unreachable!())
                .is_none()
        );
        let mut used = MAX_BYTES - 1;
        Slots::prepare(&processes.0[3], &mut used, || Some([code()]));
        assert!(matches!(*processes.0[3].lock().unwrap(), Slot::Cold));
    }

    #[test]
    fn direct_sparse_warmup_claims_whole_pairs_with_the_current_budget() {
        let sim = crate::SimulatorBuilder::<crate::Simulator>::new(
            "module Top (a: input logic, q: output logic) { assign q = a; }",
            "Top",
        )
        .build_interpreter()
        .unwrap();
        let mut runtime =
            HotspotRuntime::new(sim.backend.layout(), &SimulatorOptions::default()).unwrap();
        let size = SIZE;
        let slot = || {
            SharedSlot::new(Slot::Prepared(
                Some(Box::new([code(), code()])),
                Duration::from_micros(5),
            ))
        };
        let edges = Slots(Arc::from([slot(), slot(), slot(), SharedSlot::default()]));
        assert!(
            edges
                .admit(0, &mut runtime, size, || unreachable!())
                .is_some()
        );
        assert_eq!(runtime.stats().compiled_entries, 2);
        assert_eq!(runtime.stats().compile_time, Duration::from_micros(5));
        assert!(
            edges
                .admit(1, &mut runtime, size - 1, || unreachable!())
                .is_none()
        );
        assert_eq!(runtime.stats().compiled_entries, 2);
        // The simulator took the fourth slot first. The worker cannot
        // overwrite this decision even if it has already started building.
        assert!(edges.admit(3, &mut runtime, size, || None).is_none());
        assert!(matches!(*edges.0[3].lock().unwrap(), Slot::Claimed));
        assert!(runtime.cancel());
        assert!(
            edges
                .admit(2, &mut runtime, size, || unreachable!())
                .is_none()
        );
        assert_eq!(runtime.stats().compiled_entries, 2);
    }
}
