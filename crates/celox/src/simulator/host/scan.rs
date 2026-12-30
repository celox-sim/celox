use super::*;
use celox_design::HostRequestSite;
use celox_runtime::Halt;
use celox_runtime::scan::Input;

struct FileInput<'a> {
    files: &'a mut celox_runtime::file_io::FileIo,
    descriptor: u32,
}
impl Input for FileInput<'_> {
    fn read_byte(&mut self) -> std::io::Result<Option<u8>> {
        self.files.read_byte(self.descriptor)
    }
    fn unread_byte(&mut self, byte: u8) -> std::io::Result<()> {
        self.files.unread_byte(self.descriptor, byte)
    }
}

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_scan_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        _timestamp: u64,
    ) -> Result<(), Halt> {
        let process_scope = self.process_scope(site.process.index());
        crate::simulator::pure_requests::run_scan_request(
            &mut self.backend,
            site,
            || process_scope,
            |backend, descriptor, format, destinations, scope, time| {
                let files = backend
                    .heap_mut()
                    .memory_file_reader_mut()
                    .and_then(|reader| {
                        reader
                            .as_any_mut()
                            .downcast_mut::<crate::HostMemoryFileReader>()
                    })
                    .expect("a simulator's heap holds its file I/O")
                    .file_io_mut();
                celox_runtime::scan::scan_fields_with_time(
                    &mut FileInput { files, descriptor },
                    format,
                    destinations,
                    false,
                    scope,
                    time,
                )
            },
        )?;
        self.dirty = true;
        Ok(())
    }
}
