//! Publish the scheduling loop and its drivers as a single entry. The
//! direct cache owns the pending set and snapshots throughout execution.
//! A hole (e.g. a driver with a call) returns its ordinal to the same
//! ordered pass. Feedback ranges keep their regular fixed-point boundary.
use super::*;
use crate::backend::hotspot::HotspotRuntime;
use crate::backend::native::scalar_driver::{
    Counter, Output,
    schedule::{self, Action, Driver, Layout, Progress, Schedule, Watch},
};

// Assemble only newly active drivers. Inspecting the entire design for
// every batch makes the total cost quadratic in the number of drivers.
// Bound both page size and fanout so compilation cannot grow quadratically
// on designs with a single heavily shared word.
const BATCH: usize = 128;
// Direct wire copies have no expression compiler to count visits.
// Wait for repeated use so the first batch skips reset-only wiring.
const WIRE_VISITS: u8 = 6;
const PAGE_ENTRIES: usize = 16_384;
const MAX_LISTENERS: usize = 192;

#[derive(Default)]
pub(super) struct NativePass {
    code: Option<Schedule>,
    visits: Vec<u8>,
    collected: usize,
    candidates: Vec<usize>,
    #[cfg(test)]
    runs: usize,
}

impl WireCopy {
    fn action(&self) -> Option<Action<'static>> {
        let mut out = Output {
            offset: self.target,
            width: self.width,
            four_state: self.plane != 0,
            changes: None,
            rises: None,
            falls: None,
        };
        if let Some(c) = &self.counters {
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
                        four_state: v.is_4state,
                    });
                }
            }
        }
        Action::wire(self.source, self.plane, self.shift, out)
    }
}

impl Cache {
    #[cfg(test)]
    pub(in crate::backend::interp) fn scheduled_passes(&self) -> usize {
        self.native.runs
    }

    #[inline]
    pub(in crate::backend::interp::direct) fn wire_visit(&mut self, index: usize) {
        if let Some(n) = self.native.visits.get_mut(index)
            && *n < WIRE_VISITS
        {
            *n += 1;
            if *n == WIRE_VISITS {
                self.native.candidates.push(index);
            }
        }
    }

    fn compile_driver<'a>(&'a self, i: usize, runtime: &'a HotspotRuntime) -> Option<Driver<'a>> {
        let entry = self.entries[i].as_ref()?;
        if entry.always
            || entry.self_read
            || entry.outputs.is_empty()
            || entry.outputs.len() > 12
            || self.memory_reads.contains_key(&i)
        {
            return None;
        }
        let action = match &self.copies[i] {
            Some(copy) if self.native.visits[i] == WIRE_VISITS => copy.action()?,
            Some(_) => return None,
            None => runtime.scalar_action(i)?,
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
        Some(Driver {
            action,
            activity,
            writes,
        })
    }

    pub(in crate::backend::interp::direct) fn prepare_schedule(
        &mut self,
        backend: &mut InterpBackend,
    ) {
        let Some(runtime) = backend.hotspots.as_mut() else {
            return;
        };
        if self.entries.is_empty()
            || self.copies.len() != self.entries.len()
            || backend.layout.trace.is_some()
            || backend.layout.settle.is_some()
            || !backend.four_state
            || runtime.pass_budget() == 0
        {
            return;
        }
        if self.native.visits.is_empty() {
            self.native.visits.resize(self.entries.len(), 0);
        }
        // Wire visits only cross the threshold once, and a scalar driver
        // is published at most once. Keep both streams until a page fills.
        let ready = runtime.scalar_drivers();
        self.native
            .candidates
            .extend_from_slice(&ready[self.native.collected..]);
        self.native.collected = ready.len();
        if self.native.candidates.len() < BATCH {
            return;
        }
        let start = std::time::Instant::now();
        let layout = Layout {
            state: backend.memory.len_words(),
            pending: self.pending.len(),
            previous: self.previous.len(),
            activity: self.waits.activity_words().len(),
        };
        let mut page = self
            .native
            .code
            .take()
            .or_else(|| Schedule::new(self.entries.len(), layout));
        let bytes = if let Some(pass) = &mut page {
            let mut candidates = std::mem::take(&mut self.native.candidates);
            let n = candidates.len().min(PAGE_ENTRIES);
            candidates[..n].sort_unstable();
            let drivers = candidates
                .drain(..n)
                .filter_map(|i| {
                    let driver = self.compile_driver(i, runtime)?;
                    driver.valid(layout).then_some((i, driver))
                })
                .collect::<Vec<_>>();
            let bytes = pass
                .extend_sparse(&drivers, runtime.pass_budget())
                .unwrap_or(0);
            self.native.candidates = candidates;
            bytes
        } else {
            0
        };
        self.native.code = page;
        runtime.record_pass(bytes, start.elapsed());
    }

    #[inline]
    pub(in crate::backend::interp::direct) fn scheduled(
        &mut self,
        backend: &mut InterpBackend,
        cursor: usize,
        end: usize,
    ) -> Option<Progress> {
        let code = self.native.code.as_ref()?;
        let runtime = backend.hotspots.as_mut()?;
        let progress = code.run(
            backend.memory.as_mut_slice(),
            &mut self.pending,
            &mut self.previous,
            self.waits.activity_words(),
            cursor,
            end,
        )?;
        runtime.record_driver_calls(progress.calls);
        #[cfg(test)]
        {
            self.native.runs += usize::from(progress.processed > 0);
        }
        Some(progress)
    }
}
