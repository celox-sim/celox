use super::*;
use celox_design::HostRequestSite;
use celox_runtime::Halt;

pub(crate) use crate::simulator::format::format_message;
pub(super) use crate::simulator::format::format_result;

impl<B: SimBackend> Simulator<B> {
    /// `$sformatf` (IEEE 1800-2023 21.3.3): the result is what `$write`
    /// prints for the same format and arguments.
    pub(crate) fn run_format_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), Halt> {
        let process_scope = self.process_scope(site.process.index());
        crate::simulator::format::run_format_request(
            &mut self.backend,
            site,
            process_scope,
            timestamp,
        )?;
        self.dirty = true;
        Ok(())
    }
}
