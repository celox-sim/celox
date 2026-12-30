use super::*;
use celox_design::HostRequestSite;
use celox_runtime::Halt;

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_distribution_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        _timestamp: u64,
    ) -> Result<(), Halt> {
        crate::simulator::pure_requests::run_distribution_request(&mut self.backend, site)
    }
}
