//! Format-dispatching waveform output: VCD text or binary FST behind the
//! recording contract the simulator already drives for VCD.
use crate::fst::FstWriter;
use crate::vcd::{VcdExternalSignalDesc, VcdSignalDesc, VcdStatistics, VcdWriter};
use num_bigint::BigUint;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::Path;

/// Statistics shared by both waveform encoders.
pub type WaveformStatistics = VcdStatistics;

/// A waveform file format Celox can record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WaveformFormat {
    #[default]
    Vcd,
    Fst,
}

impl WaveformFormat {
    /// Pick the format for an output path: `.fst` (any case) selects FST,
    /// matching the `$dumpfile` convention of other simulators; every other
    /// path keeps the VCD default.
    pub fn from_path<P: AsRef<Path>>(path: P) -> Self {
        match path.as_ref().extension().and_then(|ext| ext.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("fst") => Self::Fst,
            _ => Self::Vcd,
        }
    }

    /// The conventional file extension for the format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Vcd => "vcd",
            Self::Fst => "fst",
        }
    }
}

/// A waveform writer in whichever format was selected for its destination.
/// Method behavior follows [`VcdWriter`]; see [`FstWriter`] for the FST
/// finalization and flushing differences.
#[allow(
    clippy::large_enum_variant,
    reason = "a simulator owns at most one waveform writer, whose buffers are heap-allocated"
)]
pub enum WaveformWriter<W: Write + Seek = File> {
    Vcd(VcdWriter<W>),
    Fst(FstWriter<W>),
}

impl WaveformWriter<File> {
    pub fn new<P: AsRef<Path>>(
        path: P,
        format: WaveformFormat,
        descs: &[VcdSignalDesc],
    ) -> io::Result<Self> {
        Self::new_with_time_precision(path, format, descs, celox_design::TimePrecision::default())
    }

    pub fn new_with_time_precision<P: AsRef<Path>>(
        path: P,
        format: WaveformFormat,
        descs: &[VcdSignalDesc],
        time_precision: celox_design::TimePrecision,
    ) -> io::Result<Self> {
        Ok(match format {
            WaveformFormat::Vcd => Self::Vcd(VcdWriter::new_with_time_precision(
                path,
                descs,
                time_precision,
            )?),
            WaveformFormat::Fst => Self::Fst(FstWriter::new_with_time_precision(
                path,
                descs,
                time_precision,
            )?),
        })
    }

    /// Finish the current file and continue the waveform, in the same
    /// format, in a new file at `path`. Its timestamps start over.
    pub fn restart<P: AsRef<Path>>(&mut self, path: P) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.restart(path),
            Self::Fst(writer) => writer.restart(path),
        }
    }
}

// The order of memory signals is fixed by registration. Keep header IDs,
// external signals and cached values in place, replacing only addresses
// and the activity index. Validate the full map before changing a writer.
pub(crate) fn relocate_memory(
    descs: &mut [VcdSignalDesc],
    groups: &mut fxhash::FxHashMap<usize, Vec<usize>>,
    resolve: impl Fn(&VcdSignalDesc) -> Option<usize>,
) -> Option<usize> {
    let mut end = 0;
    let mut offsets = Vec::with_capacity(descs.len());
    for desc in descs.iter() {
        let offset = resolve(desc)?;
        let size = if desc.width == 0 {
            celox_heap::HANDLE_BYTES
        } else {
            desc.width
                .div_ceil(8)
                .checked_mul(if desc.is_4state { 2 } else { 1 })?
        };
        end = end.max(offset.checked_add(size)?);
        offsets.push(offset);
    }
    groups.clear();
    for (index, (desc, offset)) in descs.iter_mut().zip(offsets).enumerate() {
        desc.offset = offset;
        groups
            .entry(offset / celox_state_layout::TRACE_GROUP_BYTES)
            .or_default()
            .push(index);
    }
    Some(end)
}

impl<W: Write + Seek> WaveformWriter<W> {
    pub fn from_writer_with_time_precision(
        writer: W,
        format: WaveformFormat,
        descs: &[VcdSignalDesc],
        time_precision: celox_design::TimePrecision,
    ) -> Self {
        match format {
            WaveformFormat::Vcd => Self::Vcd(VcdWriter::from_writer_with_time_precision(
                writer,
                descs,
                time_precision,
            )),
            WaveformFormat::Fst => Self::Fst(FstWriter::from_writer_with_time_precision(
                writer,
                descs,
                time_precision,
            )),
        }
    }

    pub fn format(&self) -> WaveformFormat {
        match self {
            Self::Vcd(_) => WaveformFormat::Vcd,
            Self::Fst(_) => WaveformFormat::Fst,
        }
    }

    pub fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.flush(),
            Self::Fst(writer) => writer.flush(),
        }
    }

    pub fn into_inner(self) -> io::Result<W> {
        match self {
            Self::Vcd(writer) => writer.into_inner(),
            Self::Fst(writer) => writer.into_inner(),
        }
    }

    pub fn statistics(&self) -> WaveformStatistics {
        match self {
            Self::Vcd(writer) => writer.statistics(),
            Self::Fst(writer) => writer.statistics(),
        }
    }

    pub fn last_timestamp(&self) -> Option<u64> {
        match self {
            Self::Vcd(writer) => writer.last_timestamp(),
            Self::Fst(writer) => writer.last_timestamp(),
        }
    }

    /// Move an open trace to another layout of the same signals. The
    /// resolver must preserve each width and plane count. Return None
    /// without changing the writer if a location is unavailable.
    #[doc(hidden)]
    pub fn relocate(&mut self, resolve: impl Fn(&VcdSignalDesc) -> Option<usize>) -> Option<()> {
        match self {
            Self::Vcd(writer) => writer.relocate(resolve),
            Self::Fst(writer) => writer.relocate(resolve),
        }
    }

    pub fn rescan(&mut self) {
        match self {
            Self::Vcd(writer) => writer.rescan(),
            Self::Fst(writer) => writer.rescan(),
        }
    }

    pub fn set_byte_limit(&mut self, limit: u64) {
        match self {
            Self::Vcd(writer) => writer.set_byte_limit(limit),
            Self::Fst(writer) => writer.set_byte_limit(limit),
        }
    }

    pub fn checkpoint(
        &mut self,
        command: &str,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.checkpoint(command, timestamp, memory, external),
            Self::Fst(writer) => writer.checkpoint(command, timestamp, memory, external),
        }
    }

    /// Emit a checkpoint with access to the current SystemVerilog strings.
    pub fn checkpoint_backend<B: crate::backend::SimBackend>(
        &mut self,
        command: &str,
        timestamp: u64,
        backend: &B,
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        let (ptr, size) = backend.memory_as_ptr();
        // SAFETY: backend execution is suspended during the checkpoint.
        let memory = unsafe { std::slice::from_raw_parts(ptr, size) };
        match self {
            Self::Vcd(writer) => writer.checkpoint_with_heap(
                command,
                timestamp,
                memory,
                external,
                Some(backend.heap()),
            ),
            Self::Fst(writer) => writer.checkpoint_with_heap(
                command,
                timestamp,
                memory,
                external,
                Some(backend.heap()),
            ),
        }
    }

    pub fn dump(&mut self, timestamp: u64, memory: &[u8]) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.dump(timestamp, memory),
            Self::Fst(writer) => writer.dump(timestamp, memory),
        }
    }

    pub fn dump_with_external(
        &mut self,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.dump_with_external(timestamp, memory, external),
            Self::Fst(writer) => writer.dump_with_external(timestamp, memory, external),
        }
    }

    pub fn dump_with_activity(
        &mut self,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        activity: Option<&[usize]>,
    ) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.dump_with_activity(timestamp, memory, external, activity),
            Self::Fst(writer) => writer.dump_with_activity(timestamp, memory, external, activity),
        }
    }

    pub fn dump_backend<B: crate::backend::SimBackend>(
        &mut self,
        timestamp: u64,
        backend: &mut B,
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.dump_backend(timestamp, backend, external),
            Self::Fst(writer) => writer.dump_backend(timestamp, backend, external),
        }
    }

    pub fn add_external_signals(&mut self, descs: &[VcdExternalSignalDesc]) -> io::Result<()> {
        match self {
            Self::Vcd(writer) => writer.add_external_signals(descs),
            Self::Fst(writer) => writer.add_external_signals(descs),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_trace_keeps_values_and_observes_new_activity_groups() {
        const GROUP: usize = celox_state_layout::TRACE_GROUP_BYTES;
        let desc = |name: &str, offset, width, is_4state| VcdSignalDesc {
            name: name.into(),
            scope: "top".into(),
            offset,
            width,
            is_4state,
        };
        let descs = [
            desc("a", 0, 1, false),
            desc("b", 8, 64, false),
            desc("c", 16, 8, true),
        ];
        for format in [WaveformFormat::Vcd, WaveformFormat::Fst] {
            let mut writer = WaveformWriter::from_writer_with_time_precision(
                std::io::Cursor::new(Vec::new()),
                format,
                &descs,
                Default::default(),
            );
            let mut before = [0; 18];
            before[0] = 1;
            before[8] = 12;
            before[17] = 4;
            writer.dump(0, &before).unwrap();
            let first = writer.statistics().changes;
            assert!(
                writer
                    .relocate(|d| (d.offset < 16).then_some(d.offset + GROUP))
                    .is_none()
            );
            writer.dump(1, &before).unwrap();
            let mut after = vec![0; GROUP + 18];
            after[GROUP..].copy_from_slice(&before);
            writer.relocate(|d| Some(d.offset + GROUP)).unwrap();
            writer.dump(2, &after).unwrap();
            assert_eq!(writer.statistics().changes, first);
            after[GROUP] = 0;
            after[GROUP + 9] = 1;
            after[GROUP + 17] = 0;
            writer
                .dump_with_activity(3, &after, &[], Some(&[1]))
                .unwrap();
            assert_eq!(writer.statistics().changes, first + 3);
            // Moving back also lowers the minimum memory size.
            writer.relocate(|d| d.offset.checked_sub(GROUP)).unwrap();
            writer.dump(4, &before).unwrap();
            assert_eq!(writer.statistics().changes, first + 6);
            writer.into_inner().unwrap();
        }
    }

    #[test]
    fn format_follows_the_fst_extension() {
        assert_eq!(WaveformFormat::from_path("waves.fst"), WaveformFormat::Fst);
        assert_eq!(WaveformFormat::from_path("waves.FST"), WaveformFormat::Fst);
        assert_eq!(WaveformFormat::from_path("waves.vcd"), WaveformFormat::Vcd);
        assert_eq!(WaveformFormat::from_path("dump"), WaveformFormat::Vcd);
    }
}
