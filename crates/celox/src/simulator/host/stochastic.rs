//! Simulation-local FIFO and LIFO queues (IEEE 1800-2023 20.15).
use super::*;
use celox_design::{HostRequestSite, StochasticQueueOp as Op};
use celox_runtime::{Halt, SimulatorErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct StochasticQueues {
    queues: BTreeMap<i32, Queue>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Queue {
    lifo: bool,
    capacity: usize,
    entries: VecDeque<Entry>,
    peak: usize,
    arrivals: u64,
    first_arrival: u64,
    last_arrival: u64,
    shortest_wait: Option<u64>,
    /// Integral of queue length over elapsed simulation ticks, including
    /// time already spent by jobs that are still waiting.
    area: u128,
    last_change: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    job: Word,
    info: Word,
    arrived: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Word {
    value: u32,
    mask: u32,
}

impl Word {
    fn known(self) -> Option<i32> {
        (self.mask == 0).then_some(self.value as i32)
    }
}

impl StochasticQueues {
    pub(crate) fn is_empty(&self) -> bool {
        self.queues.is_empty()
    }

    fn initialize(&mut self, id: i32, kind: Word, capacity: Word) -> Result<(), u32> {
        let lifo = match kind.known() {
            Some(1) => false,
            Some(2) => true,
            _ => return Err(4),
        };
        let capacity = capacity.known().filter(|&n| n > 0).ok_or(5u32)? as usize;
        let std::collections::btree_map::Entry::Vacant(slot) = self.queues.entry(id) else {
            return Err(6);
        };
        let mut entries = VecDeque::new();
        entries.try_reserve_exact(capacity).map_err(|_| 7u32)?;
        slot.insert(Queue {
            lifo,
            capacity,
            entries,
            peak: 0,
            arrivals: 0,
            first_arrival: 0,
            last_arrival: 0,
            shortest_wait: None,
            area: 0,
            last_change: 0,
        });
        Ok(())
    }
}

impl Queue {
    fn area_at(&self, now: u64) -> u128 {
        self.area + self.entries.len() as u128 * u128::from(now - self.last_change)
    }
    fn record_change(&mut self, now: u64) {
        self.area = self.area_at(now);
        self.last_change = now;
    }
    fn add(&mut self, job: Word, info: Word, now: u64) -> Result<(), u32> {
        if self.entries.len() == self.capacity {
            return Err(1);
        }
        self.entries.try_reserve(1).map_err(|_| 7u32)?;
        self.record_change(now);
        self.entries.push_back(Entry {
            job,
            info,
            arrived: now,
        });
        if self.arrivals == 0 {
            self.first_arrival = now;
        }
        self.last_arrival = now;
        self.arrivals += 1;
        self.peak = self.peak.max(self.entries.len());
        Ok(())
    }
    fn remove(&mut self, now: u64) -> Result<Entry, u32> {
        if self.entries.is_empty() {
            return Err(3);
        }
        self.record_change(now);
        let entry = if self.lifo {
            self.entries.pop_back()
        } else {
            self.entries.pop_front()
        }
        .expect("nonempty queue");
        let wait = now - entry.arrived;
        self.shortest_wait = Some(self.shortest_wait.map_or(wait, |old| old.min(wait)));
        Ok(entry)
    }
    fn examine(&self, code: Word, now: u64, unit: u64) -> Result<u64, u32> {
        let (ticks, samples) = match code.known() {
            Some(1) => return Ok(self.entries.len() as u64),
            Some(2) if self.arrivals >= 2 => (
                u128::from(self.last_arrival - self.first_arrival),
                self.arrivals - 1,
            ),
            Some(3) => return Ok(self.peak as u64),
            Some(4) => (u128::from(self.shortest_wait.ok_or(10u32)?), 1),
            Some(5) => (
                u128::from(now - self.entries.front().ok_or(10u32)?.arrived),
                1,
            ),
            Some(6) if self.arrivals != 0 => (self.area_at(now), self.arrivals),
            Some(2 | 6) => return Err(10),
            _ => return Err(8),
        };
        let divisor = u128::from(unit) * u128::from(samples);
        Ok((ticks / divisor + u128::from(ticks % divisor >= divisor.div_ceil(2))) as u64)
    }
}

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_stochastic_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        now: u64,
    ) -> Result<(), Halt> {
        let malformed = || {
            Halt::Error(SimulatorErrorCode::Runtime {
                message: "invalid stochastic queue request".into(),
                signals: Vec::new(),
            })
        };
        let op = Op::from_code(site.operation).ok_or_else(malformed)?;
        let (inputs, outputs) = match op {
            Op::Initialize | Op::Add => (3, 1),
            Op::Remove => (1, 3),
            Op::Full => (1, 2),
            Op::Examine => (3, 2),
        };
        if site.args.len() != inputs || site.results.len() != outputs {
            return Err(malformed());
        }
        let read = |i: usize| {
            let (value, mask) = self.backend.get_four_state(site.args[i].id);
            Word {
                value: value.iter_u32_digits().next().unwrap_or(0),
                mask: mask.iter_u32_digits().next().unwrap_or(0),
            }
        };
        let id = read(0);
        let unit = if op == Op::Examine {
            let (v, m) = self.backend.get_four_state(site.args[2].id);
            u64::try_from(v)
                .ok()
                .filter(|n| *n != 0 && m.bits() == 0)
                .ok_or_else(malformed)?
        } else {
            1
        };
        let mut values = Vec::new();
        let status = (|| -> Result<(), u32> {
            let id = id.known().ok_or(2u32)?;
            if op == Op::Initialize {
                return self.stochastic_queues.initialize(id, read(1), read(2));
            }
            let q = self.stochastic_queues.queues.get_mut(&id).ok_or(2u32)?;
            match op {
                Op::Add => q.add(read(1), read(2), now)?,
                Op::Remove => {
                    let entry = q.remove(now)?;
                    for word in [entry.job, entry.info] {
                        values.push((u64::from(word.value), u64::from(word.mask)));
                    }
                }
                Op::Full => values.push((u64::from(q.entries.len() == q.capacity), 0)),
                Op::Examine => values.push((q.examine(read(1), now, unit)?, 0)),
                Op::Initialize => unreachable!(),
            }
            Ok(())
        })()
        .err()
        .unwrap_or(0);
        for output in &site.results[values.len()..outputs - 1] {
            let mask = if output.width == 64 {
                u64::MAX
            } else {
                u64::from(u32::MAX)
            };
            values.push((mask, mask));
        }
        values.push((u64::from(status), 0));
        for (output, (value, mask)) in site.results.iter().zip(values) {
            if self.backend.layout().four_state && output.id.is_4state {
                self.backend
                    .set_four_state(output.id, value.into(), mask.into());
            } else {
                self.backend.set_wide(output.id, (value & !mask).into());
            }
        }
        Ok(())
    }
}
