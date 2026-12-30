//! Simulation-local FIFO and LIFO queues (IEEE 1800-2023 20.15).
use super::*;
use celox_design::HostRequestSite;
use celox_runtime::Halt;

pub(crate) use crate::simulator::stochastic::StochasticQueues;

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_stochastic_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        now: u64,
    ) -> Result<(), Halt> {
        crate::simulator::stochastic::run_stochastic_request(
            &mut self.backend,
            &mut self.stochastic_queues,
            site,
            now,
        )
    }
}
