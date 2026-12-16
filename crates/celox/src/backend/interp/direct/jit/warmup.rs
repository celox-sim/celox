//! Prepare scalar clock entries on the existing JIT worker after the
//! sparse plan is live. The simulation thread owns admission, including
//! the code budget, slot bounds and pairing of sample with publication.
use super::*;
use std::time::{Duration, Instant};

// Keep speculation small relative to the 64 MiB hotspot cache. Stop
// before a large number of tiny domains can delay demand compilation.
const MAX_DOMAINS: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;
type Pair = [HotspotCode; 2];

#[derive(Default)]
enum Slot {
    #[default]
    Cold,
    Prepared(Option<Box<Pair>>, Duration),
    Claimed,
}

#[expect(
    clippy::disallowed_types,
    reason = "the JIT worker and simulation thread exchange ownership of each unpublished pair"
)]
type SharedSlot = std::sync::Mutex<Slot>;

#[derive(Clone, Default)]
pub(super) struct Edges(Arc<[SharedSlot]>);

impl Edges {
    pub(super) fn admit(
        &self,
        id: usize,
        runtime: &mut HotspotRuntime,
        size: usize,
        compile: impl FnOnce() -> Option<Pair>,
    ) -> Option<[Arc<HotspotCode>; 2]> {
        // Never hold the lock across compilation. If demand catches up,
        // the worker discards its result and moves on to the next domain.
        if let Some(slot) = self.0.get(id)
            && let Slot::Prepared(code, elapsed) =
                std::mem::replace(&mut *slot.lock().unwrap(), Slot::Claimed)
        {
            return runtime.admit_scalars(size, code.map(|pair| *pair), elapsed);
        }
        runtime.compile_scalars(size, compile)
    }
}

pub(super) struct Inputs {
    pub(super) edges: Edges,
    signals: Arc<Vec<SignalRef>>,
    masks: Vec<Vec<usize>>,
    size: usize,
}

impl Inputs {
    pub(super) fn new(program: &Program, size: usize) -> Self {
        let count = program.domains.len().min(MAX_DOMAINS);
        Self {
            edges: Edges((0..count).map(|_| SharedSlot::default()).collect()),
            signals: program.signals.clone(),
            masks: (0..count)
                .map(|i| program.cache.masks(i).to_vec())
                .collect(),
            size,
        }
    }

    pub(super) fn prepare(
        self,
        job: &Job,
        layout: &MemoryLayout,
        cancel: &crate::backend::compile_cancel::CompileCancel,
    ) {
        let mut bytes = 0;
        for (id, slot) in self.edges.0.iter().enumerate() {
            if bytes >= MAX_BYTES || cancel.is_cancelled() {
                break;
            }
            let Some(slots) = job.source.shadows.get(id) else {
                continue;
            };
            if slots.is_empty() || !matches!(*slot.lock().unwrap(), Slot::Cold) {
                continue;
            }
            let start = Instant::now();
            let pair = driver::edge(
                &self.signals,
                &job.observer,
                &job.domains[id],
                &self.masks[id],
                slots,
                layout,
                self.size,
            );
            let elapsed = start.elapsed();
            if let Some(pair) = &pair {
                bytes = pair
                    .iter()
                    .fold(bytes, |total, code| total.saturating_add(code.code_size));
                if bytes > MAX_BYTES {
                    break;
                }
            }
            let mut slot = slot.lock().unwrap();
            if matches!(*slot, Slot::Cold) {
                *slot = Slot::Prepared(pair.map(Box::new), elapsed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::native::scalar_driver::block::Step;
    use crate::backend::native::scalar_driver::{Operation, Output};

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
        let size = 4096;
        let code = || {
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
                size,
            )
            .unwrap()
        };
        let slot = || {
            SharedSlot::new(Slot::Prepared(
                Some(Box::new([code(), code()])),
                Duration::from_micros(5),
            ))
        };
        let edges = Edges(Arc::from([slot(), slot(), slot(), SharedSlot::default()]));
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
