//! Deferred assertion queues shared by `Simulator` and `TimedInterpExecutor`.

use super::runtime_events::RawRuntimeEvent;
use celox_design::{AssertionDeferral, DeferredSite, RuntimeEventSite};

/// Host identities are deliberately outside core checkpoints. A restored
/// activation slot must not flush reports left by a different execution.
#[derive(Clone, Default)]
pub(in crate::simulator) struct DeferredOwnerContext {
    pub(in crate::simulator) ordinary: u64,
    pub(in crate::simulator) current: Option<u64>,
    pub(in crate::simulator) processes: crate::HashMap<usize, u64>,
}

impl DeferredOwnerContext {
    pub(in crate::simulator) fn owner(&self) -> u64 {
        self.current.unwrap_or(self.ordinary)
    }
}

#[derive(Clone)]
pub(in crate::simulator) struct DeferredReport {
    /// The flush-point site whose queue holds it, or [`PROCESS_QUEUE`].
    pub(in crate::simulator) queue: u32,
    pub(in crate::simulator) owner: u64,
    pub(in crate::simulator) region: AssertionDeferral,
    pub(in crate::simulator) event: RawRuntimeEvent,
}

/// The queue of the action of a function unit: that of the process the
/// unit runs in, whichever its flush-point site (see
/// [`celox_design::DeferredSite::ProcessAction`]).
pub(in crate::simulator) const PROCESS_QUEUE: u32 = u32::MAX;

#[derive(Clone)]
pub(in crate::simulator) struct DeferredLoss {
    pub(in crate::simulator) region: AssertionDeferral,
    pub(in crate::simulator) count: u64,
}

/// The actions of deferred assertions that wait in the queue of their
/// process until they mature (IEEE 1800-2023 16.4.1).
#[derive(Clone, Default)]
pub(in crate::simulator) struct DeferredQueues {
    /// How the events of each site are deferred, and whether the site is
    /// fatal, by site id. Empty without deferred assertions.
    pub(in crate::simulator) sites: Vec<Option<(DeferredSite, bool)>>,
    /// Waiting actions in issue order, with their queue and region.
    pub(in crate::simulator) waiting: Vec<DeferredReport>,
    /// Events lost to the ring since the last maturity, in a design with
    /// fatal deferred actions: they may have held one. Cancellation must
    /// discard only losses belonging to that execution, too.
    pub(in crate::simulator) missed: crate::HashMap<u64, DeferredLoss>,
}

impl DeferredQueues {
    pub(in crate::simulator) fn from_sites(sites: &[RuntimeEventSite]) -> Self {
        let has_deferred = sites.iter().any(|site| site.deferred.is_some());
        let site_table = if has_deferred {
            sites
                .iter()
                .map(|site| site.deferred.map(|d| (d, site.kind.is_fatal())))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            sites: site_table,
            waiting: Vec::new(),
            missed: crate::HashMap::default(),
        }
    }

    pub(in crate::simulator) fn is_enabled(&self) -> bool {
        !self.sites.is_empty()
    }

    pub(in crate::simulator) fn resolve_handles(&mut self, heap: &celox_heap::Heap) {
        for report in &mut self.waiting {
            report.event.resolve_handles(heap);
        }
    }

    /// Filter an incoming raw event through deferred assertion queues.
    /// Returns `Some(event)` when the event should be forwarded immediately
    /// to the ready queue, or `None` when it was consumed as a deferred
    /// action or flush point.
    pub(in crate::simulator) fn intercept(
        &mut self,
        event: RawRuntimeEvent,
        owners: &DeferredOwnerContext,
    ) -> Option<RawRuntimeEvent> {
        if let RawRuntimeEvent::Event { site_id, .. } = &event
            && let Some(Some((deferred, _))) = self.sites.get(*site_id)
        {
            let site = *site_id as u32;
            match *deferred {
                DeferredSite::FlushPoint => self.flush(site, owners),
                DeferredSite::ProcessFlushPoint => self.flush_process(owners),
                DeferredSite::Action { queue, region } => {
                    self.waiting.push(DeferredReport {
                        queue,
                        owner: owners.owner(),
                        region,
                        event,
                    });
                }
                DeferredSite::ProcessAction { region } => {
                    self.waiting.push(DeferredReport {
                        queue: PROCESS_QUEUE,
                        owner: owners.owner(),
                        region,
                        event,
                    });
                }
            }
            return None;
        }
        if let RawRuntimeEvent::Missed { count } = event
            && self.sites.iter().flatten().any(|&(_, fatal)| fatal)
        {
            // Lost records have no site identity. Fail conservatively in
            // the earliest region that could have contained a fatal action.
            let region = if self.sites.iter().flatten().any(|(site, fatal)| {
                *fatal
                    && matches!(
                        site,
                        DeferredSite::Action {
                            region: AssertionDeferral::Observed,
                            ..
                        } | DeferredSite::ProcessAction {
                            region: AssertionDeferral::Observed,
                        }
                    )
            }) {
                AssertionDeferral::Observed
            } else {
                AssertionDeferral::Final
            };
            self.missed
                .entry(owners.owner())
                .or_insert(DeferredLoss { region, count: 0 })
                .count += count;
        }
        Some(event)
    }

    /// Discard the actions waiting in queue `queue`.
    pub(in crate::simulator) fn flush(&mut self, queue: u32, owners: &DeferredOwnerContext) {
        let owner = owners.owner();
        self.waiting.retain(|report| {
            report.owner != owner || (report.queue != queue && report.queue != PROCESS_QUEUE)
        });
        if owners.current.is_some() {
            self.missed.remove(&owner);
        }
    }

    /// Discard the actions waiting in the active process's queue.
    pub(in crate::simulator) fn flush_process(&mut self, owners: &DeferredOwnerContext) {
        if owners.current.is_none() {
            return;
        }
        let owner = owners.owner();
        self.waiting.retain(|report| report.owner != owner);
        self.missed.remove(&owner);
    }

    /// Mature one region, forwarding matured actions to `on_ready`.
    /// Returns a fatal/missed raw event if maturity halted the simulation.
    pub(in crate::simulator) fn mature(
        &mut self,
        region: AssertionDeferral,
        mut on_ready: impl FnMut(RawRuntimeEvent),
    ) -> Option<RawRuntimeEvent> {
        let waiting = std::mem::take(&mut self.waiting);
        let mut missed = 0;
        self.missed.retain(|_, loss| {
            if loss.region == region {
                missed += loss.count;
                false
            } else {
                true
            }
        });
        let fatal = (missed > 0).then_some(RawRuntimeEvent::Missed { count: missed });
        for report in waiting {
            if report.region != region {
                self.waiting.push(report);
                continue;
            }
            on_ready(report.event.clone());
            if let RawRuntimeEvent::Event { site_id, .. } = &report.event
                && let Some(Some((_, true))) = self.sites.get(*site_id)
            {
                // No further actions run after a known fatal action.
                self.waiting.clear();
                self.missed.clear();
                return fatal.or(Some(report.event));
            }
        }
        fatal
    }
}
