//! Host-side execution of IEEE 1800-2023 21.7.1 VCD tasks.
pub(crate) mod ports;
use crate::ir::SignalSlot;
#[allow(unused_imports)]
pub(super) use crate::simulator::vcd::{
    DumpComponent, DumpTarget, decode_dump_target, dump_target_matches, generated_dump_components,
    instance_dump_components,
};
use crate::{Simulator, backend::SimBackend};
use celox_design::HostRequestSite;
use celox_runtime::Halt;
use num_traits::{ToPrimitive, Zero};

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_vcd_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), Halt> {
        // VcdTask discriminants are stable within one compiled artifact.
        let result = self.vcd_request(site, timestamp);
        result.map_err(|message| {
            Halt::Error(crate::RuntimeErrorCode::Runtime {
                message,
                signals: Vec::new(),
            })
        })
    }

    pub(super) fn request_owner<A>(
        &self,
        site: &HostRequestSite<A>,
    ) -> Option<&crate::ir::RuntimeInstance> {
        crate::simulator::vcd::request_owner(
            &self.program.design,
            &self.program.runtime_schema,
            site,
        )
    }

    pub(crate) fn request_filename(
        &self,
        arg: &celox_design::HostRequestValue<SignalSlot>,
        value: &num_bigint::BigUint,
    ) -> Result<String, String> {
        crate::simulator::vcd::request_filename(&self.backend, arg, value)
    }

    fn vcd_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), String> {
        let mut args = Vec::new();
        for arg in &site.args {
            let (value, mask) = self.backend.get_four_state(arg.id);
            if !mask.is_zero() {
                return Err("VCD task argument contains x or z".into());
            }
            if (matches!(site.operation, 1 | 6) || site.operation == 11 && args.is_empty())
                && arg.signed
                && arg.width > 0
                && value.bit((arg.width - 1) as u64)
            {
                return Err("VCD depth and size arguments must be nonnegative".into());
            }
            args.push(value);
        }
        let io_error = |error: std::io::Error| format!("VCD task failed: {error}");
        match site.operation {
            0 => {
                if self.sv_vcd.started.is_some() {
                    return Err("$dumpfile must execute before $dumpvars".into());
                }
                let path = args
                    .first()
                    .map(|arg| self.request_filename(&site.args[0], arg))
                    .transpose()?
                    .unwrap_or_else(|| "dump.vcd".into());
                self.sv_vcd.path = Some(path.into());
            }
            1 => {
                if self.sv_vcd.started.is_some_and(|time| time != timestamp) {
                    return Err(
                        "all $dumpvars calls must execute at the same simulation time".into(),
                    );
                }
                let selection = crate::simulator::vcd::select_dumpvars_descs(
                    &self.program.design,
                    &self.program.runtime_schema,
                    &self.backend,
                    site,
                    &args,
                    self.trace_max_array,
                )?;
                let mut external = Vec::new();
                for (index, mut desc) in self.components.trace_descriptors().into_iter().enumerate()
                {
                    if !selection.hidden_root
                        && desc.scope != selection.top_name
                        && !desc.scope.starts_with(&format!("{}.", selection.top_name))
                    {
                        desc.scope = format!("{}.{}", selection.top_name, desc.scope);
                    }
                    if dump_target_matches(
                        &generated_dump_components(&desc.scope),
                        &generated_dump_components(&desc.name),
                        false,
                        &selection.targets,
                        selection.levels,
                    ) {
                        external.push((index, desc));
                    }
                }
                if selection.descs.is_empty()
                    && external.is_empty()
                    && !selection.names_instances
                    && !selection.excluded_by_max_array
                {
                    return Err("$dumpvars selection matches no dumpable variables".into());
                }
                for desc in selection.descs {
                    if !self
                        .sv_vcd
                        .selections
                        .iter()
                        .any(|old| old.scope == desc.scope && old.name == desc.name)
                    {
                        self.sv_vcd.selections.push(desc);
                    }
                }
                for (index, desc) in external {
                    if !self
                        .sv_vcd
                        .external_selections
                        .iter()
                        .any(|(old, _)| *old == index)
                    {
                        self.sv_vcd.external_selections.push((index, desc));
                    }
                }
                self.sv_vcd.started = Some(timestamp);
                self.sv_vcd.pending = true;
            }
            2 => self.flush_vcd().map_err(io_error)?,
            3..=5 => {
                let command = match site.operation {
                    3 => "dumpon",
                    4 => "dumpoff",
                    _ => "dumpall",
                };
                self.sv_vcd.suspended =
                    site.operation == 4 || (site.operation == 5 && self.sv_vcd.suspended);
                let external = self.vcd_external_values();
                if let Some(writer) = self.vcd_writer.as_mut() {
                    writer
                        .checkpoint_backend(command, timestamp, &self.backend, &external)
                        .map_err(io_error)?;
                }
            }
            6 => {
                self.sv_vcd.limit = args
                    .first()
                    .and_then(ToPrimitive::to_u64)
                    .ok_or("$dumplimit requires a nonnegative 64-bit size")?;
                if let Some(writer) = self.vcd_writer.as_mut() {
                    writer.set_byte_limit(self.sv_vcd.limit);
                }
            }
            7..=12 => self.port_request(site, timestamp, &args)?,
            _ => return Err("unknown VCD task operation".into()),
        }
        Ok(())
    }

    pub(super) fn source_vcd_external_values(
        &self,
    ) -> Vec<(num_bigint::BigUint, num_bigint::BigUint)> {
        let values = self.components.trace_values();
        self.sv_vcd
            .external_selections
            .iter()
            .map(|(index, _)| values[*index].clone())
            .collect()
    }

    pub(crate) fn vcd_external_values(&self) -> Vec<(num_bigint::BigUint, num_bigint::BigUint)> {
        if self.sv_vcd.source_writer {
            let values = self.components.trace_values();
            self.sv_vcd
                .active_external_indices
                .iter()
                .map(|index| values[*index].clone())
                .collect()
        } else {
            self.components.trace_values()
        }
    }

    pub(crate) fn start_sv_vcd(&mut self, timestamp: u64) -> std::io::Result<()> {
        if !self.sv_vcd.pending {
            return Ok(());
        }
        let path = self
            .sv_vcd
            .path
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("dump.vcd"));
        // Retire the buffered stream before File::create can truncate the
        // same path. Dropping the old handle later must not publish stale bytes.
        if let Some(old) = self.vcd_writer.as_mut() {
            old.flush()?;
        }
        self.vcd_writer = None;
        // Extension selects the format: `$dumpfile("waves.fst")` records FST
        // (the Icarus Verilog convention), everything else standard VCD.
        let mut writer = crate::WaveformWriter::new_with_time_precision(
            path,
            crate::WaveformFormat::from_path(path),
            &self.sv_vcd.selections,
            self.program.design.time_precision,
        )?;
        writer.set_byte_limit(self.sv_vcd.limit);
        let external_descs = self
            .sv_vcd
            .external_selections
            .iter()
            .map(|(_, desc)| desc.clone())
            .collect::<Vec<_>>();
        writer.add_external_signals(&external_descs)?;
        if self.sv_vcd.suspended {
            writer.checkpoint_backend(
                "dumpoff",
                timestamp,
                &self.backend,
                &self.source_vcd_external_values(),
            )?;
        }
        self.vcd_writer = Some(writer);
        self.sv_vcd.source_writer = true;
        self.sv_vcd.active_external_indices = self
            .sv_vcd
            .external_selections
            .iter()
            .map(|(index, _)| *index)
            .collect();
        self.sv_vcd.pending = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn relaxed_limit_rescans_consumed_backend_writes() {
        for new_limit in [0, 1_000_000] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("resume.vcd");
            let source = "module Top(output logic [3:0] value); initial value=0; endmodule";
            let mut simulation = crate::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("vcd.sv"))],
                "Top",
            )
            .vcd(&path)
            .build()
            .unwrap();
            simulation.run_until(0).unwrap();
            simulation
                .simulator
                .vcd_writer
                .as_mut()
                .unwrap()
                .set_byte_limit(1);
            let value = simulation.signal("value");
            simulation.modify(|io| io.set(value, 3u8)).unwrap();
            simulation.run_until(1).unwrap();
            // Limit changes made by the host do not themselves dirty a group,
            // so this exercises the empty activity list on resumption.
            simulation
                .simulator
                .vcd_writer
                .as_mut()
                .unwrap()
                .set_byte_limit(new_limit);
            simulation.run_until(2).unwrap();
            simulation.flush_vcd().unwrap();
            let text = std::fs::read_to_string(path).unwrap();
            assert!(text.contains("#2\nb11 "), "limit {new_limit}: {text}");
        }
    }
}
