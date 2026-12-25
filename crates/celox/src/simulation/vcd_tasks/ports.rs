//! Extended VCD port streams (IEEE 1800-2023 21.7.3–21.7.4).
use super::*;
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use std::{fmt::Write, io};

const LIMIT_COMMENT: &[u8] = b"$comment dumpports file size limit reached $end\n";

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct PortStreams {
    started: Option<u64>,
    time: u64,
    files: std::collections::BTreeMap<String, PortFile>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PortFile {
    fd: u32,
    scopes: Vec<celox_design::InstanceId>,
    ports: Vec<Port>,
    header: String,
    commands: Vec<u32>,
    suspended: bool,
    timestamp: Option<u64>,
    size: u64,
    limit: Option<u64>,
    limited: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Port {
    signal: SignalSlot,
    output: bool,
    strengths: (u8, u8),
    last: Option<(BigUint, BigUint)>,
}

impl PortFile {
    fn write(&mut self, io: &mut celox_runtime::file_io::FileIo, text: &str) -> io::Result<()> {
        if self.limited || text.is_empty() {
            return Ok(());
        }
        io.write(self.fd, text.as_bytes())?;
        self.size = self.size.saturating_add(text.len() as u64);
        if self.limit.is_some_and(|limit| self.size >= limit) {
            io.write(self.fd, LIMIT_COMMENT)?;
            self.size = self.size.saturating_add(LIMIT_COMMENT.len() as u64);
            self.limited = true;
        }
        Ok(())
    }

    fn record<B: SimBackend>(
        &mut self,
        sim: &mut Simulator<B>,
        time: u64,
        command: Option<u32>,
    ) -> io::Result<()> {
        if self.suspended && matches!(command, None | Some(8))
            || !self.suspended && command == Some(9)
        {
            return Ok(());
        }
        match command {
            Some(8) => self.suspended = true,
            Some(9) => self.suspended = false,
            _ => {}
        }
        if self.limited {
            return Ok(());
        }
        let mut text = String::new();
        if let Some(op) = command {
            text.push_str(match op {
                7 => "$dumpports\n",
                8 => "$dumpportsoff\n",
                9 => "$dumpportson\n",
                10 => "$dumpportsall\n",
                _ => unreachable!(),
            });
        }
        for (i, port) in self.ports.iter_mut().enumerate() {
            let bits = sim.backend.get_four_state(port.signal);
            if command.is_none() && port.last.as_ref() == Some(&bits) {
                continue;
            }
            let mut values = String::with_capacity(port.signal.width);
            let mut zero = String::with_capacity(port.signal.width);
            let mut one = String::with_capacity(port.signal.width);
            let (s0, s1) = port.strengths;
            for n in (0..port.signal.width as u64).rev() {
                let unknown = command == Some(8) || bits.1.bit(n);
                let set = command == Some(8) || bits.0.bit(n);
                let (value, low, high) = match (unknown, set) {
                    (false, false) => (if port.output { 'L' } else { 'D' }, s0, 0),
                    (false, true) => (if port.output { 'H' } else { 'U' }, 0, s1),
                    (true, false) => (if port.output { 'T' } else { 'Z' }, 0, 0),
                    (true, true) => (if port.output { 'X' } else { 'N' }, s0, s1),
                };
                values.push(value);
                zero.push(char::from(b'0' + low));
                one.push(char::from(b'0' + high));
            }
            writeln!(text, "p{values} {zero} {one} <{i}").unwrap();
            port.last = Some(bits);
        }
        if command.is_some() {
            text.push_str("$end\n");
        }
        if !text.is_empty() && self.timestamp != Some(time) {
            text.insert_str(0, &format!("#{time}\n"));
            self.timestamp = Some(time);
        }
        self.write(sim.files_mut(), &text)
    }

    fn sample<B: SimBackend>(&mut self, sim: &mut Simulator<B>, time: u64) -> io::Result<()> {
        if !self.header.is_empty() {
            let header = std::mem::take(&mut self.header);
            self.write(sim.files_mut(), &header)?;
            self.record(sim, time, Some(7))?;
        }
        for command in std::mem::take(&mut self.commands) {
            self.record(sim, time, Some(command))?;
        }
        self.record(sim, time, None)
    }
}

impl PortStreams {
    #[cfg(hotspot_jit)]
    pub(crate) fn relocate(
        &mut self,
        resolve: impl Fn(SignalSlot) -> Option<SignalSlot>,
    ) -> Option<()> {
        for file in self.files.values_mut() {
            for port in &mut file.ports {
                port.signal = resolve(port.signal)?;
            }
        }
        Some(())
    }

    pub(crate) fn last_timestamp(&self) -> Option<u64> {
        self.files.values().filter_map(|file| file.timestamp).max()
    }

    pub(crate) fn descriptors(&self) -> impl Iterator<Item = u32> + '_ {
        self.files.values().map(|file| file.fd)
    }

    pub(crate) fn active(&self) -> bool {
        !self.files.is_empty()
    }
}

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn sample_evcd(&mut self, time: u64) -> io::Result<()> {
        if !self.sv_vcd.ports.active() {
            return Ok(());
        }
        if self
            .sv_vcd
            .ports
            .last_timestamp()
            .is_some_and(|last| time < last)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "EVCD timestamp precedes a recorded value",
            ));
        }
        let mut streams = std::mem::take(&mut self.sv_vcd.ports);
        streams.time = time;
        let result = streams
            .files
            .values_mut()
            .try_for_each(|f| f.sample(self, time));
        self.sv_vcd.ports = streams;
        result
    }

    pub(crate) fn close_evcd(&mut self, time: Option<u64>) -> io::Result<()> {
        let time = time.unwrap_or(self.sv_vcd.ports.time);
        self.sample_evcd(time)?;
        for f in std::mem::take(&mut self.sv_vcd.ports.files).into_values() {
            self.files_mut()
                .write(f.fd, format!("$vcdclose #{time} $end\n").as_bytes())?;
            self.files_mut().close(f.fd)?;
        }
        Ok(())
    }

    pub(super) fn port_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        time: u64,
        args: &[BigUint],
    ) -> Result<(), String> {
        let limit = site.operation == 11;
        let path = args
            .get(usize::from(limit))
            .map(|v| self.request_filename(&site.args[usize::from(limit)], v))
            .transpose()?;
        if site.operation == 7 {
            let path = path.unwrap_or_else(|| "dumpports.vcd".into());
            if self.sv_vcd.ports.started.is_some_and(|t| t != time) {
                return Err("all $dumpports calls must execute at the same simulation time".into());
            }
            if self.sv_vcd.ports.files.contains_key(&path) {
                return Err(format!("duplicate $dumpports filename {path}"));
            }
            let design = &self.program.design;
            let owner = self
                .request_owner(site)
                .ok_or("$dumpports process has no owning instance")?;
            let root = design
                .instances()
                .find(|i| i.path.0.is_empty())
                .ok_or("missing root instance")?;
            let top = DumpComponent::name(root.module_name.clone());
            let tops = if design.hidden_root {
                design
                    .instances()
                    .filter(|i| i.path.0.len() == 1)
                    .map(|i| DumpComponent::name(i.path.0[0].0.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            let owner_path = instance_dump_components(owner, &top);
            let mut targets = Vec::new();
            for name in &site.strings {
                let target = decode_dump_target(name, &top, &tops, &owner_path)?;
                let instance = design
                    .instances()
                    .find(|i| {
                        !target.package
                            && !design.is_package_instance(i.id)
                            && instance_dump_components(i, &top) == target.components
                    })
                    .ok_or("$dumpports selection must name a module instance")?;
                targets.push(instance);
            }
            if targets.is_empty() {
                targets.push(owner);
            }
            let mut scopes = Vec::new();
            let mut ports = Vec::new();
            let (scale, unit) = design.time_precision.vcd_timescale();
            let mut header = format!("$timescale {scale} {unit} $end\n");
            for instance in targets {
                if scopes.contains(&instance.id)
                    || self
                        .sv_vcd
                        .ports
                        .files
                        .values()
                        .any(|f| f.scopes.contains(&instance.id))
                {
                    return Err("duplicate module in $dumpports scopes".into());
                }
                scopes.push(instance.id);
                let mut scope = Vec::new();
                if !design.hidden_root {
                    scope.push(root.module_name.as_str());
                }
                scope.extend(instance.display_path.iter().map(String::as_str));
                writeln!(header, "$scope module {} $end", scope.join(".")).unwrap();
                for port in design
                    .evcd_ports
                    .get(&instance.id)
                    .ok_or("no EVCD port metadata for module")?
                {
                    let strengths = port.strengths.ok_or_else(|| {
                        format!(
                            "$dumpports cannot determine the driver contributions of port {}",
                            port.name
                        )
                    })?;
                    let range = port
                        .range
                        .map(|(a, b)| format!("[{a}:{b}]"))
                        .unwrap_or_else(|| "1".into());
                    writeln!(
                        header,
                        "$var port {range} <{} {} $end",
                        ports.len(),
                        port.name
                    )
                    .unwrap();
                    ports.push(Port {
                        signal: self.backend.resolve_signal(&port.address),
                        output: port.output,
                        strengths,
                        last: None,
                    });
                }
                header.push_str("$upscope $end\n");
            }
            header.push_str("$enddefinitions $end\n");
            let fd = self.files_mut().open(&path, Some("w"));
            if fd == 0 {
                return Err(format!("$dumpports could not open {path}"));
            }
            self.sv_vcd.ports.files.insert(
                path,
                PortFile {
                    fd,
                    scopes,
                    ports,
                    header,
                    commands: Vec::new(),
                    suspended: false,
                    timestamp: None,
                    size: 0,
                    limit: None,
                    limited: false,
                },
            );
            self.sv_vcd.ports.started = Some(time);
        } else {
            let size = if limit {
                Some(
                    args.first()
                        .and_then(ToPrimitive::to_u64)
                        .ok_or("invalid $dumpportslimit size")?,
                )
            } else {
                None
            };
            let mut streams = std::mem::take(&mut self.sv_vcd.ports);
            let result = streams
                .files
                .iter_mut()
                .filter(|(name, _)| path.as_ref().is_none_or(|p| p == *name))
                .try_for_each(|(_, f)| match site.operation {
                    8..=10 if f.header.is_empty() => f.record(self, time, Some(site.operation)),
                    8..=10 => {
                        f.commands.push(site.operation);
                        Ok(())
                    }
                    11 => {
                        f.limit = size.filter(|&bytes| bytes != 0);
                        let reached =
                            f.header.is_empty() && f.limit.is_some_and(|limit| f.size >= limit);
                        if reached && !f.limited {
                            self.files_mut().write(f.fd, LIMIT_COMMENT)?;
                            f.size = f.size.saturating_add(LIMIT_COMMENT.len() as u64);
                        }
                        if f.limited && !reached {
                            for port in &mut f.ports {
                                port.last = None;
                            }
                        }
                        f.limited = reached;
                        Ok(())
                    }
                    12 => self.files_mut().flush(Some(f.fd)),
                    _ => unreachable!(),
                });
            self.sv_vcd.ports = streams;
            result.map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
