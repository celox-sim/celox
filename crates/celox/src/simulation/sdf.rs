//! Runtime SystemVerilog SDF annotation (IEEE 1800-2023 32).
//! Each specify path publishes the address of its transition table. A call
//! updates those tables in file order. Only a new transition samples a delay,
//! so reannotation never retimes an event that is already pending.
mod delays;
mod parser;

use super::vcd_tasks::{DumpComponent, decode_dump_target, instance_dump_components};
use crate::{Simulator, backend::SimBackend, ir::SignalSlot};
use celox_design::{HostRequestKind, HostRequestSite, Severity};
use celox_runtime::Halt;
use num_bigint::BigUint;
use num_traits::Zero;
use parser::Port;
use std::{collections::BTreeMap, fmt::Write};

type PathIndex = BTreeMap<Vec<String>, Vec<Path>>;

struct Path {
    cell_type: String,
    input: Port,
    edge: Option<parser::Edge>,
    output: Port,
    precision_fs: u64,
    tick_fs: u64,
    table: SignalSlot,
}

fn unescape(name: &str) -> &str {
    name.strip_prefix('\\').unwrap_or(name)
}

fn component_name(component: &DumpComponent) -> String {
    let mut name = String::new();
    for c in unescape(&component.name).chars() {
        if matches!(c, '[' | ']' | '\\') {
            name.push('\\');
        }
        name.push(c);
    }
    for index in &component.indices {
        write!(name, "[{index}]").unwrap();
    }
    name
}

impl<B: SimBackend> Simulator<B> {
    pub(super) fn run_sdf_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
    ) -> Result<(), Halt> {
        self.annotate(site).map_err(|message| {
            Halt::Error(crate::RuntimeErrorCode::Runtime {
                message: format!("$sdf_annotate: {message}"),
                signals: Vec::new(),
            })
        })
    }

    fn sdf_paths(
        &self,
        site: &HostRequestSite<SignalSlot>,
        selection: &str,
    ) -> Result<PathIndex, String> {
        let design = &self.program.design;
        let root = design.root_instance().ok_or("missing design root")?;
        let top = DumpComponent::name(root.module_name.clone());
        let owner = self.request_owner(site).ok_or("missing annotation scope")?;
        let owner = instance_dump_components(owner, &top);
        let scope = if selection.is_empty() {
            owner
        } else {
            let tops = if design.hidden_root {
                design
                    .top_instances()
                    .into_iter()
                    .map(|i| DumpComponent::name(i.path.0[0].0.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            let target = decode_dump_target(selection, &top, &tops, &owner)?;
            if target.package
                || !design
                    .instances()
                    .any(|i| instance_dump_components(i, &top) == target.components)
            {
                return Err(format!(
                    "{} is not a module instance",
                    target
                        .components
                        .iter()
                        .map(component_name)
                        .collect::<Vec<_>>()
                        .join(".")
                ));
            }
            target.components
        };

        let mut paths = PathIndex::new();
        for entry in &self.program.runtime_schema.host_request_sites {
            if entry.kind != HostRequestKind::Sdf || entry.operation != 1 {
                continue;
            }
            let [result] = entry.results.as_slice() else {
                return Err("missing module path delay table".into());
            };
            // Direct processes share the root's storage, so their relocated
            // scope takes precedence over the address of their table.
            let instance = if entry.scope.is_some() {
                self.request_owner(entry)
            } else {
                design.instance(result.id.instance_id)
            }
            .ok_or("missing module path scope")?;
            let location = instance_dump_components(instance, &top);
            let Some(relative) = location.strip_prefix(scope.as_slice()) else {
                continue;
            };
            let [input, output, precision, tick, fields @ ..] = entry.strings.as_slice() else {
                return Err("malformed module path metadata".into());
            };
            let relative = relative.iter().map(component_name).collect();
            paths.entry(relative).or_default().push(Path {
                cell_type: unescape(&instance.module_name).into(),
                input: Port::new(
                    unescape(input).into(),
                    fields.get(1).map_or("", String::as_str),
                )?,
                edge: match fields.first().map(String::as_str) {
                    Some("posedge") => Some(parser::Edge::Posedge),
                    Some("negedge") => Some(parser::Edge::Negedge),
                    _ => None,
                },
                output: Port::new(
                    unescape(output).into(),
                    fields.get(2).map_or("", String::as_str),
                )?,
                precision_fs: precision
                    .parse()
                    .map_err(|_| "invalid module time precision")?,
                tick_fs: tick.parse().map_err(|_| "invalid simulation tick")?,
                table: self.backend.resolve_signal(&result.id),
            });
        }
        Ok(paths)
    }

    fn annotate(&mut self, site: &HostRequestSite<SignalSlot>) -> Result<(), String> {
        let [file] = site.args.as_slice() else {
            return Err("missing filename".into());
        };
        let (value, mask) = self.backend.get_four_state(file.id);
        if !mask.is_zero() {
            return Err("filename contains X or Z".into());
        }
        let filename = self.request_filename(file, &value)?;
        let option = |index: usize| site.strings.get(index).map_or("", String::as_str);
        let mtm = option(3);
        let mtm = if mtm.is_empty() || mtm.eq_ignore_ascii_case("TOOL_CONTROL") {
            match self.sdf_corner {
                crate::SdfCorner::Minimum => "MINIMUM",
                crate::SdfCorner::Typical => "TYPICAL",
                crate::SdfCorner::Maximum => "MAXIMUM",
            }
        } else {
            mtm
        };
        let options = delays::Options::new(mtm, option(4), option(5))?;
        let paths = self.sdf_paths(site, option(0))?;
        let text = self
            .files_mut()
            .read_to_string(&filename)
            .map_err(|e| format!("{filename}: {e}"))?;
        let parser::DelayFile {
            timescale_fs,
            cells,
            mut warnings,
        } = parser::parse(&text).map_err(|e| format!("{filename}: {e}"))?;
        let mut log = String::new();
        for cell in cells {
            let instances: Vec<_> = match &cell.instance {
                Some(name) => paths.get_key_value(name).into_iter().collect(),
                None => paths.iter().collect(),
            };
            let targets = instances
                .into_iter()
                .flat_map(|(name, paths)| paths.iter().map(move |p| (name, p)))
                .filter(|(_, p)| p.cell_type == cell.cell_type)
                .collect::<Vec<_>>();
            for io in cell.paths {
                let mut matched = false;
                for (name, path) in &targets {
                    if io.edge.is_some() && io.edge != path.edge
                        || !io.input.covers(&path.input)
                        || !io.output.covers(&path.output)
                    {
                        continue;
                    }
                    let (bits, _) = self.backend.get_four_state(path.table);
                    let mut words = bits.iter_u64_digits();
                    let current = std::array::from_fn(|_| words.next().unwrap_or(0));
                    let updated = options.apply(
                        &io,
                        timescale_fs,
                        path.precision_fs,
                        path.tick_fs,
                        current,
                    )?;
                    let bits = updated.iter().rev().fold(BigUint::zero(), |bits, &ticks| {
                        (bits << 64usize) | BigUint::from(ticks)
                    });
                    self.backend.set_wide(path.table, bits);
                    matched = true;
                    if !option(2).is_empty() {
                        writeln!(
                            log,
                            "{} {} IOPATH {} {} {updated:?} ticks",
                            cell.cell_type,
                            name.join("."),
                            io.input,
                            io.output
                        )
                        .unwrap();
                    }
                }
                if !matched {
                    let name = cell
                        .instance
                        .as_ref()
                        .map_or_else(|| "*".into(), |i| i.join("."));
                    warnings.push(format!(
                        "no matching specify path for {} {name} IOPATH {} {}",
                        cell.cell_type, io.input, io.output
                    ));
                }
            }
        }
        for warning in warnings {
            let message = format!("$sdf_annotate: {filename}: {warning}");
            self.report_file_message(Severity::Warning, &message, None, None);
            if !option(2).is_empty() {
                writeln!(log, "Warning: {message}").unwrap();
            }
        }
        let logfile = option(2);
        if !logfile.is_empty() {
            let files = self.files_mut();
            let fd = files.open(logfile, Some("w"));
            if fd == 0 {
                return Err(format!("cannot open {logfile}"));
            }
            let result = files.write(fd, log.as_bytes());
            let close = files.close(fd);
            result.and(close).map_err(|e| format!("{logfile}: {e}"))?;
        }
        Ok(())
    }
}
