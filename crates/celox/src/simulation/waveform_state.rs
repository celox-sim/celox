//! Source waveform effects are owned and persisted by the embedding system.
use super::Simulation;
use crate::{SimBackend, simulator::SvVcdControl};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// Source-driven waveform configuration, separate from core execution state.
/// A host can serialize this alongside a core checkpoint and reconnect output
/// to a new segment when restoring. Already delivered waveform bytes stay external.
#[derive(Clone, Serialize, Deserialize)]
pub struct SourceWaveformState {
    control: SvVcdControl,
}

impl SourceWaveformState {
    /// Whether `$dumpvars` has started recording (including `$dumpoff`).
    pub fn is_active(&self) -> bool {
        self.control.started.is_some()
    }

    /// Requested source output path, or the SystemVerilog default.
    pub fn path(&self) -> &Path {
        self.control
            .path
            .as_deref()
            .unwrap_or(Path::new("dump.vcd"))
    }
}

#[cfg(hotspot_jit)]
impl<B: SimBackend> crate::Simulator<B> {
    /// A live scheduler switch retains the open stream, headers, byte
    /// budget and comparison history. Both layouts keep every observable
    /// signal and pack its value and mask planes for the trace encoders.
    pub(crate) fn adopt_waveforms(
        &mut self,
        old: &mut Self,
        variables: &[(crate::SignalSlot, crate::SignalSlot)],
    ) -> Option<()> {
        if old.vcd_writer.is_none()
            && old.sv_vcd.selections.is_empty()
            && !old.sv_vcd.ports.active()
        {
            self.trace_max_array = old.trace_max_array;
            self.sv_vcd = std::mem::take(&mut old.sv_vcd);
            return Some(());
        }
        let homes: crate::HashMap<_, _> = variables
            .iter()
            .map(|&(src, dst)| (src.offset, (src, dst)))
            .collect();
        let four = self.backend.layout().four_state;
        let location = |desc: &crate::VcdSignalDesc| {
            let &(src, dst) = homes.get(&desc.offset)?;
            ((desc.width == 0 || desc.width == src.width)
                && desc.is_4state == (four && dst.is_4state))
                .then_some(dst.offset)
        };
        let mut control = old.sv_vcd.clone();
        for desc in &mut control.selections {
            desc.offset = location(desc)?;
        }
        control.ports.relocate(|signal| {
            let &(src, dst) = homes.get(&signal.offset)?;
            (signal == src).then_some(dst)
        })?;
        if let Some(writer) = &mut old.vcd_writer {
            writer.relocate(location)?;
        }
        self.vcd_writer = old.vcd_writer.take();
        self.trace_max_array = old.trace_max_array;
        self.sv_vcd = control;
        old.sv_vcd = Default::default();
        Some(())
    }
}
impl<B: SimBackend> Simulation<B> {
    /// Capture source-driven waveform controls, without capturing output bytes
    /// or modifying the core checkpoint. Explicit host-installed writers are
    /// managed by their host instead.
    pub fn source_waveform_state(&self) -> SourceWaveformState {
        SourceWaveformState {
            control: self.simulator.sv_vcd.clone(),
        }
    }

    /// Restore waveform controls after restoring the core. Supply a destination path and empty file
    /// exactly when `state.is_active()` is true. The host chooses its destination;
    /// the writer starts a standalone segment at the restored simulation time,
    /// with saved selections, suspension and a fresh per-file byte-limit budget.
    /// Restoring inactive source controls preserves an existing host-installed
    /// writer; an existing source-driven writer is closed.
    ///
    /// # Safety
    /// State must be an unmodified snapshot from this same compiled design and
    /// compatible Celox build. Serialized selections contain memory offsets and
    /// external signal indices; never restore untrusted or foreign state.
    pub unsafe fn restore_source_waveform(
        &mut self,
        state: SourceWaveformState,
        output: Option<(PathBuf, File)>,
    ) -> io::Result<()> {
        if state.is_active() != output.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "waveform output does not match saved recording state",
            ));
        }
        self.simulator.flush_vcd()?;
        // Source controls own source-driven output. An inactive snapshot must
        // not disable a writer explicitly configured by the embedding host.
        if self.simulator.sv_vcd.source_writer || output.is_some() {
            self.simulator.vcd_writer = None;
        }
        self.simulator.sv_vcd = state.control;
        let Some((path, output)) = output else {
            return Ok(());
        };
        let sim = &mut self.simulator;
        let format = crate::WaveformFormat::from_path(&path);
        sim.sv_vcd.path = Some(path);
        let mut writer = crate::WaveformWriter::from_writer_with_time_precision(
            output,
            format,
            &sim.sv_vcd.selections,
            sim.program.design.time_precision,
        );
        writer.set_byte_limit(sim.sv_vcd.limit);
        writer.add_external_signals(
            &sim.sv_vcd
                .external_selections
                .iter()
                .map(|(_, desc)| desc.clone())
                .collect::<Vec<_>>(),
        )?;
        sim.sv_vcd.active_external_indices = sim
            .sv_vcd
            .external_selections
            .iter()
            .map(|(index, _)| *index)
            .collect();
        sim.sv_vcd.source_writer = true;
        sim.sv_vcd.pending = false;
        writer.checkpoint_backend(
            if sim.sv_vcd.suspended {
                "dumpoff"
            } else {
                "dumpall"
            },
            self.state.time(),
            &sim.backend,
            &sim.source_vcd_external_values(),
        )?;
        writer.flush()?;
        sim.vcd_writer = Some(writer);
        Ok(())
    }
}
