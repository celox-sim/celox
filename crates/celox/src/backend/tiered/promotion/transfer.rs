//! Bind the two finalized layouts on the compiler thread. Nothing in
//! this module needs a live simulation to decide which process or signal
//! a kernel represents.
use super::*;
use crate::ir::RuntimeProgram;
use celox_frontend_core::direct::SuspensionKind::{Event, Join, Request, Timer};
use celox_frontend_sv::Resume;

pub(super) struct Direct {
    pub procedures: Vec<Option<ProcedureId>>,
    pub projection: crate::backend::interp::Projection,
    pub program: Arc<RuntimeProgram>,
    pub layout: Arc<MemoryLayout>,
}

impl Direct {
    pub(super) fn address(
        &self,
        key: celox_frontend_core::SourceAddr,
    ) -> Result<AbsoluteAddr, SimulatorError> {
        self.projection
            .aliases
            .get(&key)
            .copied()
            .or_else(|| {
                self.program
                    .design
                    .instance_variable(key.instance_id, key.var_id)
                    .map(|v| v.address)
            })
            .ok_or_else(|| failure(&format!("missing direct declaration {key:?}")))
    }
}

mod calls;
use calls::Call;

struct Kernel {
    // Process identity is unique, even when several edge loops use a
    // single waiter in the direct scheduler. Only the stop is shared.
    source: usize,
    wait_owner: usize,
    resume: Vec<Option<Resume>>,
    calls: HashMap<u32, Call>,
}

/// Every declaration needs a binding for live handles, waits and waves.
/// Only the owner of each native home may initialize its contents. In the
/// direct layout an elided identity wire still has an unused slot.
#[derive(Default)]
pub(super) struct Variables {
    pub(super) bindings: Vec<(SignalSlot, SignalSlot)>,
    pub(super) addr_bindings: Vec<(AbsoluteAddr, AbsoluteAddr)>,
    owners: usize,
}

impl Variables {
    pub(super) fn bind(
        &mut self,
        aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
        old_addr: AbsoluteAddr,
        address: &AbsoluteAddr,
        pair: (SignalSlot, SignalSlot),
    ) {
        self.addr_bindings.push((old_addr, *address));
        let index = self.bindings.len();
        self.bindings.push(pair);
        if !aliases.contains_key(address) {
            // Keep the physical copies together without another copy list.
            self.bindings.swap(self.owners, index);
            self.owners += 1;
        }
    }

    pub(super) fn copy(&self, from: &TieredBackend, to: &mut TieredBackend) {
        Transfer::copy(&self.bindings[..self.owners], from, to);
    }
}

struct CombFiredTargetTransfer {
    direct: SignalSlot,
    lsb: usize,
    width: usize,
    default_value: BigUint,
    default_mask: BigUint,
}

struct CombFiredTransfer {
    fired: SignalSlot,
    targets: Vec<CombFiredTargetTransfer>,
}

pub(crate) struct Transfer {
    comb_initialized: Vec<SignalSlot>,
    comb_inputs: Vec<(SignalSlot, usize, SignalSlot)>,
    comb_fired: Vec<CombFiredTransfer>,
    pub(super) variables: Variables,
    pub(super) histories: Vec<(SignalSlot, SignalSlot)>,
    pub(super) captures: Vec<(usize, SignalSlot, SignalSlot)>,
    pub(super) monitors: HashMap<usize, usize>,
    kernels: Vec<Option<Kernel>>,
    source_count: usize,
    // Indexed for validation of the captured state, never for choosing
    // a destination. Only wait loops with a compiled driver can retire.
    retired: Vec<(usize, Option<(u16, usize)>)>,
}

// File site numbers are local to a process. The global IDs are used
// by already registered monitors in the running simulation.
fn file_sites(program: &RuntimeProgram) -> HashMap<usize, Vec<(usize, u32)>> {
    let mut groups = HashMap::default();
    for (index, site) in program.runtime_schema.host_request_sites.iter().enumerate() {
        if site.kind == celox_design::HostRequestKind::FileIo && !site.process.is_function_site() {
            groups
                .entry(site.process.index())
                .or_insert_with(Vec::new)
                .push((index, site.operation));
        }
    }
    groups
}

fn waits(program: &RuntimeProgram) -> Vec<Vec<&celox_design::WaitSite<AbsoluteAddr>>> {
    let mut groups = vec![Vec::new(); program.runtime_schema.processes.len()];
    for wait in &program.runtime_schema.wait_sites {
        groups[wait.process].push(wait);
    }
    groups
}

fn request(
    program: &RuntimeProgram,
    process: usize,
    site: u32,
) -> Option<&celox_design::HostRequestSite<AbsoluteAddr>> {
    celox_design::host_request_site(
        program
            .runtime_schema
            .host_request_sites
            .iter()
            .filter(|s| s.process.index() == process),
        celox_design::HostRequestKind::Process,
        site,
    )
}

impl Transfer {
    pub(super) fn link(
        direct: Direct,
        target: &LaidOutProgram,
        mut bindings: TierBindings,
    ) -> Result<Self, SimulatorError> {
        let source = &direct.program;
        let compiled = target.runtime();
        let mut ids = HashMap::default();
        let map = &direct.projection;
        let mut assigned = vec![false; map.origins.len()];
        if map.origins.len() != source.runtime_schema.processes.len() {
            return Err(failure("direct process count changed during projection"));
        }
        for (index, &origin) in map.origins.iter().enumerate() {
            let id = direct.procedures[origin];
            if let Some(id) = id
                && ids.insert(id, index).is_some()
            {
                return Err(failure("duplicate source procedure"));
            }
        }
        let from_files = file_sites(source);
        let to_files = file_sites(compiled);
        let mut monitors = HashMap::default();
        let from_waits = waits(source);
        let to_waits = waits(compiled);
        let target_layout = target.layout();
        let mut variables = Variables::default();
        let mut bind_operands =
            |src: &AbsoluteAddr, dst: &AbsoluteAddr| -> Result<(), SimulatorError> {
                let from = signal(&direct.layout, src)?;
                let to = signal(target_layout, dst)?;
                if from.width != to.width {
                    return Err(failure("incompatible captured operand widths"));
                }
                variables.bind(&target.storage_aliases, *src, dst, (from, to));
                Ok(())
            };
        let mut streams = Vec::new();
        for (procedure, kind, to) in bindings.frame_streams {
            if !target_layout.offsets.contains_key(&to) {
                continue;
            }
            let &src = ids
                .get(&procedure)
                .ok_or_else(|| failure("missing random stream owner"))?;
            let from = map
                .random
                .get(&src)
                .and_then(|&(unsigned, signed)| match kind {
                    celox_frontend_sv::StreamKind::Unsigned => Some(unsigned),
                    celox_frontend_sv::StreamKind::Signed => signed,
                })
                .ok_or_else(|| failure("missing process random stream"))?;
            let before = signal(&direct.layout, &from)?;
            let after = signal(target_layout, &to)?;
            if before.width != after.width {
                return Err(failure("inconsistent random stream width"));
            }
            streams.push((src, before, after));
        }
        let mut captured = Vec::new();
        let mut kernels = Vec::with_capacity(to_waits.len());
        for (index, slots) in compiled.runtime_schema.processes.iter().enumerate() {
            // Declaration initializers have completed at any time-slot
            // boundary, including those folded by only one compiler.
            if bindings.publications.contains(&slots.resume)
                || (slots.kind == celox_design::ProcessKind::Initializer
                    && bindings
                        .continuations
                        .get(&slots.resume)
                        .is_none_or(|c| !ids.contains_key(&c.procedure)))
            {
                kernels.push(None);
                continue;
            }
            let link = bindings
                .continuations
                .remove(&slots.resume)
                .ok_or_else(|| failure("native kernel has no declaration"))?;
            let src = ids
                .remove(&link.procedure)
                .ok_or_else(|| failure("native kernel has no direct procedure"))?;
            assigned[src] = true;
            for (before, after) in link.monitors {
                let (&(old, kind), &(new, operation)) = from_files
                    .get(&src)
                    .and_then(|f| f.get(before as usize))
                    .zip(to_files.get(&index).and_then(|f| f.get(after as usize)))
                    .ok_or_else(|| failure("unknown monitor registration"))?;
                if kind != operation {
                    return Err(failure("monitor registration kind changed"));
                }
                monitors.insert(old, new);
            }
            captured.extend(link.captures.into_iter().map(|(from, to)| (src, from, to)));
            let wait_owner = map.wait_owner[src];
            for stop in &map.suspensions[wait_owner] {
                let resume = link.entries.get(stop.entry).copied().flatten();
                let missing = || {
                    failure(&format!(
                        "missing {:?} suspension {} at {:?} in the scheduled kernel",
                        link.procedure, stop.entry, stop.kind
                    ))
                };
                let resume = resume
                    .filter(|r| r.pc != 0 && r.source == stop.kind)
                    .ok_or_else(missing)?;
                match (stop.kind, resume.target) {
                    (Event(from), Event(to)) => {
                        let before = from_waits[wait_owner].get(from).ok_or_else(missing)?;
                        let after = to_waits[index].get(to).ok_or_else(missing)?;
                        if before.named.len() != after.named.len() {
                            return Err(missing());
                        }
                        // A mixed control captures its named handles on
                        // entry. Ordinary edge terms can be reordered.
                        for (&x, &y) in before.named.iter().zip(&after.named) {
                            bind_operands(&before.terms[x].0, &after.terms[y].0)?;
                        }
                    }
                    (Request(left, from), Request(right, to)) if left == right => {
                        let before = request(source, src, from).ok_or_else(missing)?;
                        let after = request(compiled, index, to).ok_or_else(missing)?;
                        if before.args.len() != after.args.len()
                            || before.results.len() != after.results.len()
                            || before.operation & 0xff != left as u32
                            || after.operation & 0xff != right as u32
                        {
                            return Err(missing());
                        }
                        for (x, y) in before
                            .args
                            .iter()
                            .chain(&before.results)
                            .zip(after.args.iter().chain(&after.results))
                        {
                            bind_operands(&x.id, &y.id)?;
                        }
                    }
                    (Join, Join) | (Timer, Timer) => {}
                    _ => return Err(missing()),
                }
            }
            kernels.push(Some(Kernel {
                source: src,
                wait_owner,
                calls: link
                    .calls
                    .iter()
                    .map(|(&pc, target)| Ok((pc, Call::bind(&direct, link.procedure, target)?)))
                    .collect::<Result<_, SimulatorError>>()?,
                resume: link.entries,
            }));
        }
        let mut retired = Vec::new();
        for (index, &origin) in map.origins.iter().enumerate() {
            let id = direct.procedures[origin];
            if assigned[index] {
                continue;
            }
            let index = map.wait_owner[index];
            let driver = id.and_then(|id| bindings.drivers.remove(&id));
            let stops = &map.suspensions[index];
            match (stops.as_slice(), driver) {
                ([], None) => {}
                ([stop], Some((pc, site)))
                    if stop.entry == usize::from(pc)
                        && stop.kind == Event(site)
                        && site < from_waits[index].len() => {}
                _ => {
                    return Err(failure(&format!(
                        "unlinked direct process {id:?} with {} suspensions",
                        stops.len()
                    )));
                }
            }
            retired.push((index, driver));
        }
        let design = &compiled.design;
        let bind = |key: celox_frontend_core::SourceAddr,
                    address: &AbsoluteAddr|
         -> Result<(AbsoluteAddr, SignalSlot, SignalSlot), SimulatorError> {
            let previous = direct.address(key)?;
            let src = signal(&direct.layout, &previous)?;
            let dst = signal(target_layout, address)?;
            if src.width != dst.width {
                return Err(failure(&format!(
                    "declaration {key:?} changed width during scheduling: {} vs {}",
                    src.width, dst.width
                )));
            }
            Ok((previous, src, dst))
        };
        for instance in design.instances() {
            let end = bindings.declarations[instance.id.0];
            for address in instance.state_addresses() {
                if !target_layout.offsets.contains_key(address) {
                    continue;
                }
                let Some(var) = design.variable(address) else {
                    continue;
                };
                let id = var.source_id;
                if id.0 >= end.0 {
                    continue;
                }
                let key = celox_frontend_core::SourceAddr {
                    instance_id: instance.id,
                    var_id: id,
                };
                let (old_addr, src, dst) = bind(key, address)?;
                variables.bind(&target.storage_aliases, old_addr, address, (src, dst));
            }
        }
        for (key, address) in bindings.locals {
            if target_layout.offsets.contains_key(&address) {
                let (old_addr, src, dst) = bind(key, &address)?;
                variables.bind(&target.storage_aliases, old_addr, &address, (src, dst));
            }
        }
        let mut histories = Vec::new();
        for (key, address) in bindings.histories {
            if target_layout.offsets.contains_key(&address) {
                let (_, src, dst) = bind(key, &address)?;
                histories.push((src, dst));
            }
        }
        let mut captures = streams;
        for (owner, from, to) in captured {
            if target_layout.offsets.contains_key(&to) {
                let (_, src, dst) = bind(from, &to)?;
                captures.push((owner, src, dst));
            }
        }
        let mut comb_initialized = Vec::new();
        let mut comb_inputs = Vec::new();
        let mut comb_fired = Vec::new();
        for init in bindings.comb_initialized {
            if target_layout.offsets.contains_key(&init) {
                comb_initialized.push(signal(target_layout, &init)?);
            }
        }
        for (source, saved) in bindings.comb_inputs {
            if target_layout.offsets.contains_key(&saved) {
                comb_inputs.push((
                    signal(target_layout, &source.id)?,
                    source.access.lsb,
                    signal(target_layout, &saved)?,
                ));
            }
        }
        for entry in bindings.comb_fired {
            if target_layout.offsets.contains_key(&entry.fired) {
                let mut targets = Vec::with_capacity(entry.targets.len());
                for target in entry.targets {
                    let previous = direct.address(target.source)?;
                    let direct_sig = signal(&direct.layout, &previous)?;
                    targets.push(CombFiredTargetTransfer {
                        direct: direct_sig,
                        lsb: target.access.lsb,
                        width: target.access.msb - target.access.lsb + 1,
                        default_value: target.default_value,
                        default_mask: target.default_mask,
                    });
                }
                comb_fired.push(CombFiredTransfer {
                    fired: signal(target_layout, &entry.fired)?,
                    targets,
                });
            }
        }
        Ok(Self {
            comb_initialized,
            comb_inputs,
            comb_fired,
            captures,
            monitors,
            histories,
            source_count: map.origins.len(),
            variables,
            kernels,
            retired,
        })
    }

    /// The next activation starts from a settled slot. A new native
    /// scheduler would otherwise execute time-zero latch bodies again.
    pub(super) fn arm_comb(&self, from: &TieredBackend, to: &mut TieredBackend) {
        for &init in &self.comb_initialized {
            to.set_four_state_word(init, 1, 0);
        }
        for &(input, lsb, saved) in &self.comb_inputs {
            let (value, mask) = to.get_four_state(input);
            let keep = (BigUint::from(1u8) << saved.width) - 1u8;
            to.set_four_state(saved, (value >> lsb) & &keep, (mask >> lsb) & keep);
        }
        for entry in &self.comb_fired {
            let already_fired = entry.targets.iter().any(|target| {
                let (value, mask) = from.get_four_state(target.direct);
                let keep = (BigUint::from(1u8) << target.width) - 1u8;
                let actual_value = (value >> target.lsb) & &keep;
                let actual_mask = (mask >> target.lsb) & keep;
                actual_value != target.default_value || actual_mask != target.default_mask
            });
            if already_fired {
                to.set_four_state_word(entry.fired, 1, 0);
            }
        }
    }

    pub(super) fn copy(
        variables: &[(SignalSlot, SignalSlot)],
        from: &TieredBackend,
        to: &mut TieredBackend,
    ) {
        let view = celox_runtime::timing::StateView::new(from);
        for &(src, dst) in variables {
            if let Some(bytes) = view.transfer_image(src, dst) {
                if dst.is_4state
                    && let Some(array) = dst.array_layout
                    && bytes.len() == 2 * array.plane_size
                {
                    let used_bytes = array.element_width.div_ceil(8);
                    let partial_byte = !array.element_width.is_multiple_of(8) && used_bytes > 0;
                    let stride_pad = used_bytes < array.element_stride;
                    let tail_start = array.element_count * array.element_stride;
                    if partial_byte || stride_pad || tail_start < array.plane_size {
                        let top_mask = if partial_byte {
                            (1u8 << (array.element_width % 8)) - 1
                        } else {
                            0xff
                        };
                        let mut masked = bytes.to_vec();
                        for plane_base in [0, array.plane_size] {
                            for elem in 0..array.element_count {
                                let base = plane_base + elem * array.element_stride;
                                if partial_byte {
                                    masked[base + used_bytes - 1] &= top_mask;
                                }
                                if stride_pad {
                                    masked[base + used_bytes..base + array.element_stride].fill(0);
                                }
                            }
                            if tail_start < array.plane_size {
                                masked[plane_base + tail_start..plane_base + array.plane_size]
                                    .fill(0);
                            }
                        }
                        to.write_memory(dst.offset, &masked);
                    } else {
                        to.write_memory(dst.offset, bytes);
                    }
                } else if dst.is_4state
                    && dst.array_layout.is_none()
                    && dst.width != 0
                    && !dst.width.is_multiple_of(8)
                    && bytes.len() == 2 * celox_state_layout::get_byte_size(dst.width)
                {
                    let plane = bytes.len() / 2;
                    let top_mask = (1u8 << (dst.width % 8)) - 1;
                    let mut masked = bytes.to_vec();
                    masked[plane - 1] &= top_mask;
                    masked[2 * plane - 1] &= top_mask;
                    to.write_memory(dst.offset, &masked);
                } else {
                    to.write_memory(dst.offset, bytes);
                }
            } else {
                let (value, mask) = from.get_four_state(src);
                to.set_four_state(dst, value, mask);
            }
        }
    }

    pub(super) fn resume(
        &self,
        stops: &[ProcessStop],
        kernel_of: impl Fn(usize) -> usize,
    ) -> Result<Vec<ProcessEntry>, SimulatorError> {
        if stops.len() < self.source_count {
            return Err(failure("inconsistent root activation count"));
        }
        for &(src, driver) in &self.retired {
            match stops[src] {
                ProcessStop::Done => {}
                ProcessStop::Event { resume, site, .. }
                    if driver.map(|(pc, site)| (u32::from(pc), site)) == Some((resume, site)) => {}
                _ => return Err(failure("inconsistent state of retired procedure")),
            }
        }
        let mut entries = Vec::with_capacity(self.kernels.len() + stops.len() - self.source_count);
        let mut children = HashMap::default();
        for (i, kernel) in self.kernels.iter().enumerate() {
            let (source, stop) = if let Some(kernel) = kernel {
                let src = kernel.source;
                if stops.len() > self.source_count {
                    children.insert(src, i);
                }
                (Some(src), kernel.translate(stops[kernel.wait_owner])?)
            } else {
                (None, ProcessStop::Done)
            };
            entries.push(ProcessEntry {
                kernel: i,
                source,
                stop,
            });
        }
        for (source, &stop) in stops.iter().enumerate().skip(self.source_count) {
            let original = kernel_of(source);
            let Some(&kernel) = children.get(&original) else {
                if stop == ProcessStop::Done {
                    continue;
                }
                return Err(failure("child of missing kernel"));
            };
            let stop = self.kernels[kernel].as_ref().unwrap().translate(stop)?;
            entries.push(ProcessEntry {
                source: Some(source),
                kernel,
                stop,
            });
        }
        Ok(entries)
    }
}

impl Kernel {
    fn translate(&self, stop: ProcessStop) -> Result<ProcessStop, SimulatorError> {
        let pc = match stop {
            ProcessStop::Final | ProcessStop::Done => return Ok(stop),
            ProcessStop::Request { resume, .. }
            | ProcessStop::Join { resume }
            | ProcessStop::Event { resume, .. }
            | ProcessStop::Timer { resume, .. } => resume,
        };
        let next = self
            .resume
            .get(pc as usize)
            .and_then(|entry| *entry)
            .ok_or_else(|| {
                failure(&format!(
                    "invalid process {} continuation {pc}",
                    self.source
                ))
            })?;
        let resume = u32::from(next.pc);
        Ok(match (stop, next.source, next.target) {
            (ProcessStop::Join { .. }, Join, Join) => ProcessStop::Join { resume },
            (
                ProcessStop::Timer {
                    status, delay, at, ..
                },
                Timer,
                Timer,
            ) => ProcessStop::Timer {
                resume,
                status,
                delay,
                at,
            },
            (ProcessStop::Event { site, deadline, .. }, Event(from), Event(to)) if site == from => {
                ProcessStop::Event {
                    resume,
                    site: to,
                    sample: next.sample,
                    level: next.level,
                    deadline,
                }
            }
            (ProcessStop::Request { site, .. }, Request(_, from), Request(_, to))
                if site == from =>
            {
                ProcessStop::Request { resume, site: to }
            }
            _ => return Err(failure("inconsistent continuation kind")),
        })
    }
}

pub(super) fn signal(
    layout: &MemoryLayout,
    addr: &AbsoluteAddr,
) -> Result<SignalSlot, SimulatorError> {
    let offset = *layout
        .offsets
        .get(addr)
        .ok_or_else(|| failure("unallocated declaration"))?;
    Ok(SignalSlot {
        offset,
        width: layout.widths[addr],
        is_4state: layout.is_4states[addr],
        array_layout: layout.unpacked_arrays.get(addr).map(|array| {
            celox_runtime::SignalArrayLayout {
                element_width: array.element_width,
                element_count: array.element_count,
                element_stride: array.element_stride,
                plane_size: array.plane_size,
            }
        }),
    })
}
