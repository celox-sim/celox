//! Dynamic executions of a stackless kernel. Forks share lexical cells, but
//! each child owns its control slots and compiler temporaries.
use super::{SimulationState, wait::wake_in_region};
use crate::{
    SignalSlot, SimulatorErrorCode,
    backend::SimBackend,
    timing::{Halt, Value, read},
};
use celox_design::{ForkJoin, ProcessStatus};
use frame_image::{FrameImage, ImageLayout};
use std::{borrow::Cow, cmp::Reverse, sync::Arc};

pub mod frame_image;

/// A kernel can have thousands of local declarations but only a few live
/// at a time. Index the occupied slots, in frame order, without caching
/// cell IDs. Collection renumbers the cells without moving their bindings.
#[derive(Clone, Default)]
pub(super) struct LiveLocals(bit_set::BitSet<u64>);

impl LiveLocals {
    fn from_slots(locals: &[Option<usize>]) -> Self {
        Self(
            locals
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.map(|_| i))
                .collect(),
        )
    }

    fn bind(&mut self, slots: &mut [Option<usize>], index: usize, cell: Option<usize>) {
        slots[index] = cell;
        if cell.is_some() {
            self.0.insert(index);
        } else {
            self.0.remove(index);
        }
    }

    fn bindings<'a>(
        &'a self,
        locals: &'a [Option<usize>],
    ) -> impl Iterator<Item = (usize, usize)> + 'a {
        debug_assert_eq!(self.0, Self::from_slots(locals).0);
        self.0.iter().map(|i| (i, locals[i].expect("live cell")))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProcessControl {
    /// Stable ordering of concurrent children. Root kernels use zero.
    /// A scheduler slot can serve many successive children.
    #[serde(default)]
    pub spawn_order: u64,
    /// Whether a process handle names the activation: then it is
    /// [`Self::handle`], a key of
    /// [`crate::timing::ProcessState::process_handles`].
    pub exposed: bool,
    /// The heap object of the activation's process handle.
    #[serde(default)]
    pub handle: Option<u32>,
    /// A compiler-owned handle records this process (see
    /// `ProcessOp::SelfHandleInternal`): it may be controlled through
    /// that handle, but a killed one's activation stays out of reuse,
    /// since its armed variable may still name it.
    #[serde(default)]
    pub internal: bool,
    pub random: Option<u64>,
    pub killed: bool,
    pub suspended: Option<SuspendedProcess>,
    pub awaiting: Option<usize>,
    pub observes: Vec<usize>,
    pub level_wait: bool,
    /// The named events the process is blocked on.
    #[serde(default)]
    pub events: Vec<u32>,
    /// The named events whose `triggered` state the predicate of its level
    /// wait read: a trigger of one checks the predicate again.
    #[serde(default)]
    pub observed_events: Vec<u32>,
    /// While an ordered wait is pending, `events` holds its remaining sequence
    /// in reverse order. Its verdict remains here until the action block runs.
    #[serde(default)]
    pub ordered_result: Option<bool>,
    /// The semaphore whose keys the process is blocked on.
    #[serde(default)]
    pub semaphore: Option<u32>,
    /// The mailbox the process waits to put into or take from.
    #[serde(default)]
    pub mailbox: Option<u32>,
    /// The latest mixed wait was satisfied by its named-event source.
    #[serde(default)]
    pub named_match: bool,
    /// Declaration IDs of named blocks enclosing each pending control.
    /// Zero separates nested calls. Task block IDs have the high bit set.
    /// An initial zero marks a group inherited from the spawning process.
    /// A disable of such a block ends the branch itself (9.6.2).
    /// These travel with the activation, including parked calls.
    #[serde(default)]
    pub watching_blocks: Vec<u64>,
    /// Continuations of calls that a watched block may abandon.
    #[serde(default)]
    pub block_calls: Vec<BlockCall>,
}

impl ProcessControl {
    /// A branch inherits the declarations of enclosing blocks, without
    /// their return points or the parent's pending waits.
    fn branch(&self) -> Self {
        let mut watching_blocks = Vec::new();
        if !self.watching_blocks.is_empty() {
            watching_blocks.push(0);
            watching_blocks.extend(self.watching_blocks.iter().copied().filter(|&id| id != 0));
        }
        Self {
            watching_blocks,
            ..Self::default()
        }
    }

    pub(super) fn spawned_in(&self, id: u64) -> bool {
        self.watching_blocks
            .strip_prefix(&[0])
            .is_some_and(|blocks| {
                blocks
                    .iter()
                    .take_while(|&&block| block != 0)
                    .any(|&block| block == id)
            })
    }

    /// Drop the controls through the one containing the disabled block,
    /// or just the innermost control on ordinary completion. A caller can
    /// still be interrupted after a nested task has returned (9.6.2).
    pub(super) fn end_watch(&mut self, target: Option<u64>) -> Option<BlockCall> {
        let blocks = &mut self.watching_blocks;
        let end = target
            .and_then(|id| blocks.iter().position(|&block| block == id))
            .unwrap_or(blocks.len());
        blocks.truncate(blocks[..end].iter().rposition(|&id| id == 0).unwrap_or(0));
        let mut call = None;
        while self
            .block_calls
            .last()
            .is_some_and(|c| c.outer >= blocks.len())
        {
            call = self.block_calls.pop();
        }
        call.filter(|c| c.outer == blocks.len())
    }
}

/// Where to recheck a named block's generation if the call it encloses
/// is disabled while suspended in a different frame (IEEE 1800-2023 9.6.2).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockCall {
    /// Length of the enclosing watch list before the call.
    pub outer: usize,
    /// Resume point immediately after registering the watch.
    pub resume: u64,
    /// Activation call frames owned by the caller.
    pub depth: usize,
    /// Byte length of the caller's stack of compiled function frames.
    pub top: usize,
    /// Byte offset and value of the last frame's resume slot, if any.
    pub unit: Option<(usize, u64)>,
    /// The host import outside this call, zero for a pure SV caller.
    pub host_call: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SuspendedProcess {
    pub runnable: bool,
    pub wake_time: Option<u64>,
    pub wait_word: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActivationCall {
    /// A continuation emitted by this activation's kernel.
    pub resume: u32,
    /// Local index and previous cell on the first binding in this call.
    pub shadowed: Vec<(usize, Option<usize>)>,
}

impl ActivationCall {
    /// The running backend owns the current value until the activation is
    /// saved. Rebinding this slot changes which cell that save will update.
    fn shadow<B: SimBackend>(
        &mut self,
        backend: &B,
        slots: &[SignalSlot],
        index: usize,
        previous: Option<usize>,
        cells: &mut [Value],
    ) {
        if !self.shadowed.iter().any(|(i, _)| *i == index) {
            if let Some(cell) = previous {
                cells[cell] = read(backend, slots[index]);
            }
            self.shadowed.push((index, previous));
        }
    }

    /// Move each borrowed cell to its formal while the caller is suspended.
    /// Capture every source first so forwarding and swapping references do
    /// not depend on argument order. Forked siblings keep the same cell.
    fn bind_references<B: SimBackend>(
        &mut self,
        backend: &mut B,
        slots: &[SignalSlot],
        locals: &mut [Option<usize>],
        live: &mut LiveLocals,
        cells: &mut [Value],
        references: &[celox_design::CallReference],
    ) -> Result<(), Halt> {
        // Lowering coalesces aliased arguments onto one live slot. Two
        // distinct slots would diverge before the next suspension, and
        // saving the stale one could overwrite the other. Validate the
        // whole move before saving or displacing any caller values.
        for (i, binding) in references.iter().enumerate() {
            for index in [binding.actual, binding.formal] {
                let cell = locals.get(index).ok_or(SimulatorErrorCode::InternalError)?;
                if index >= slots.len() || cell.is_some_and(|id| id >= cells.len()) {
                    return Err(SimulatorErrorCode::InternalError.into());
                }
            }
            let source = locals[binding.actual];
            if source.is_none()
                || references[..i]
                    .iter()
                    .any(|other| other.formal == binding.formal || locals[other.actual] == source)
            {
                return Err(SimulatorErrorCode::InternalError.into());
            }
        }
        for binding in references {
            for index in [binding.actual, binding.formal] {
                self.shadow(backend, slots, index, locals[index], cells);
            }
        }
        for binding in references {
            // Never save a stale copy from the caller's slot over an
            // update made through the formal, even before a suspension.
            live.bind(locals, binding.actual, None);
        }
        for binding in references {
            let cell = self
                .shadowed
                .iter()
                .find(|(i, _)| *i == binding.actual)
                .and_then(|(_, cell)| *cell)
                .ok_or(SimulatorErrorCode::InternalError)?;
            live.bind(locals, binding.formal, Some(cell));
            write(backend, slots[binding.formal], &cells[cell]);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Activation {
    #[serde(default)]
    pub calls: Vec<ActivationCall>,
    #[serde(default)]
    pub control: ProcessControl,
    pub kernel: usize,
    pub parent: Option<usize>,
    /// The private slots of its frame, as the bytes of their planes (see
    /// [`FrameImage`]).
    pub private: FrameImage,
    pub locals: Vec<Option<usize>>,
    pub live: bool,
    pub pending: Vec<usize>,
    pub join: Option<(ForkJoin, Vec<usize>)>,
}
impl Activation {
    // Select by signal before decoding either plane. A single numeric
    // array in a suspended process can contain hundreds of MiB.
    fn visit_roots(
        &self,
        frame: &celox_design::ProcessFrame<SignalSlot>,
        cells: &[Value],
        needed: impl Fn(SignalSlot) -> bool,
        visit: &mut dyn FnMut(SignalSlot, Cow<'_, Value>),
    ) {
        for (index, &slot) in frame.private.iter().take(self.private.len()).enumerate() {
            if needed(slot)
                && let Some(value) = self.private.get(index)
            {
                visit(slot, Cow::Owned(value));
            }
        }
        for call in &self.calls {
            for &(slot, cell) in &call.shadowed {
                let slot = frame.locals[slot];
                if let Some(cell) = cell
                    && needed(slot)
                {
                    visit(slot, Cow::Borrowed(&cells[cell]));
                }
            }
        }
        for (&slot, &cell) in frame.locals.iter().zip(&self.locals) {
            if let Some(cell) = cell
                && needed(slot)
            {
                visit(slot, Cow::Borrowed(&cells[cell]));
            }
        }
    }

    pub(super) fn root(kernel: usize) -> Self {
        Self {
            calls: Vec::new(),
            control: ProcessControl::default(),
            kernel,
            parent: None,
            private: FrameImage::default(),
            locals: Vec::new(),
            live: true,
            pending: Vec::new(),
            join: None,
        }
    }
}
/// The bytes of the resume slot of a function unit.
const UNIT_RESUME_BYTES: usize = celox_design::PROCESS_RESUME_WIDTH.div_ceil(8);

fn write<B: SimBackend>(backend: &mut B, signal: SignalSlot, value: &Value) {
    backend.set_four_state(signal, value.0.clone(), value.1.clone());
}
impl<B: SimBackend> SimulationState<B> {
    /// Put back the frames of the calls `process` suspended inside, which
    /// other code may have overwritten since: a resumed chain finds each
    /// frame where it left it.
    pub(super) fn restore_call_stack(&mut self, backend: &mut B, process: usize) {
        if let Some(saved) = self.process_state.call_stacks.remove(&process) {
            backend.restore_call_stack(&saved.stack);
            self.stats.call_stack_restored_bytes += saved.stack.len() as u64;
        }
    }

    /// Keep the frames of the calls `process` suspended inside until it
    /// runs again, and clear its [`celox_design::ProcessSlots::call_top`].
    /// A process that finished the simulation inside a call never resumes,
    /// so its frames are dropped.
    pub(super) fn save_call_stack(&mut self, backend: &mut B, process: usize) {
        let Some(slot) = self.model.processes[process].call_top else {
            return;
        };
        let top: u32 = backend.get_as(slot);
        if top == 0 {
            return;
        }
        let status: u8 = backend.get_as(self.model.processes[process].status);
        if celox_design::ProcessStatus::from_code(status)
            == Some(celox_design::ProcessStatus::Finish)
        {
            backend.set(slot, 0u32);
            return;
        }
        let mut stack = Vec::with_capacity(top as usize);
        backend.save_call_stack(top as usize, &mut stack);
        backend.set(slot, 0u32);
        self.stats.call_stack_saves += 1;
        self.stats.call_stack_saved_bytes += u64::from(top);
        let resume = backend.get_as(self.model.processes[process].resume);
        self.process_state
            .call_stacks
            .insert(process, super::SavedCalls { resume, stack });
    }

    pub(super) fn resident_activation(&self, backend: &B, process: usize) -> usize {
        let activation = &self.process_state.activations[process];
        if cfg!(debug_assertions) {
            let frame = self.model.processes[process]
                .frame
                .as_ref()
                .expect("framed activation");
            debug_assert!(activation.live);
            // The backend itself holds the current private values. Only
            // the local cells shared with other activations have been saved.
            for (&slot, cell) in frame.locals.iter().zip(&activation.locals) {
                if let Some(cell) = cell {
                    debug_assert_eq!(read(backend, slot), self.process_state.cells[*cell]);
                }
            }
        }
        activation.kernel
    }

    pub(super) fn restore_activation(&mut self, backend: &mut B, process: usize) -> usize {
        if self.process_state.activations.is_empty() {
            if self.frame_kernels.is_empty() {
                return process;
            }
            self.process_state.activations = (0..self.kernel_count).map(Activation::root).collect();
            self.rebuild_activation_reuse();
        }
        let activation = &mut self.process_state.activations[process];
        if let Some(frame) = &self.model.processes[process].frame {
            if activation.private.is_empty() {
                let layout = Arc::new(ImageLayout::new(
                    &frame.private,
                    backend.layout().four_state,
                ));
                activation.private = FrameImage::capture(&layout, backend);
                activation.locals.resize(frame.locals.len(), None);
            } else {
                activation.private.restore(backend);
            }
            debug_assert_frame(backend, &frame.private, &activation.private);
            for (index, cell) in self.live_locals[process].bindings(&activation.locals) {
                write(
                    backend,
                    frame.locals[index],
                    &self.process_state.cells[cell],
                );
            }
        }
        activation.kernel
    }

    pub(super) fn save_activation(&mut self, backend: &B, process: usize) {
        self.save_private(backend, process);
        self.save_locals(backend, process);
    }

    pub(super) fn save_private(&mut self, backend: &B, process: usize) {
        let Some(frame) = &self.model.processes[process].frame else {
            return;
        };
        let activation = &mut self.process_state.activations[process];
        activation.private.save(backend);
        debug_assert_frame(backend, &frame.private, &activation.private);
    }

    pub(super) fn save_locals(&mut self, backend: &B, process: usize) {
        let Some(frame) = &self.model.processes[process].frame else {
            return;
        };
        let activation = &self.process_state.activations[process];
        for (index, cell) in self.live_locals[process].bindings(&activation.locals) {
            self.process_state.cells[cell] = read(backend, frame.locals[index]);
        }
    }

    pub(super) fn allocate_local(
        &mut self,
        backend: &B,
        process: usize,
        index: usize,
    ) -> Result<(), Halt> {
        if self.model.processes[process].frame.is_none() {
            return Ok(());
        }
        if self.process_state.cells.len() >= 1024
            && self.process_state.cells.len().is_multiple_of(1024)
        {
            self.collect_activation_cells();
        }
        let activation = &mut self.process_state.activations[process];
        let locals = &mut activation.locals;
        let target = locals.get(index).ok_or(SimulatorErrorCode::InternalError)?;
        if let Some(call) = activation.calls.last_mut() {
            let frame = self.model.processes[process]
                .frame
                .as_ref()
                .expect("a call requires a frame");
            call.shadow(
                backend,
                &frame.locals,
                index,
                *target,
                &mut self.process_state.cells,
            );
        }
        self.live_locals[process].bind(locals, index, Some(self.process_state.cells.len()));
        self.process_state.cells.push(Value::default());
        Ok(())
    }

    /// Frame operations are internal continuations. A final procedure may
    /// use them, including across a stop, without advancing simulation time.
    pub(super) fn advance_frame(
        &mut self,
        backend: &mut B,
        process: usize,
        action: ProcessStatus,
    ) -> Result<(), Halt> {
        match action {
            ProcessStatus::EnterCall => {
                let resume =
                    u32::try_from(backend.get_as::<u64>(self.model.processes[process].delay))
                        .map_err(|_| SimulatorErrorCode::InternalError)?;
                let frame = self.model.processes[process]
                    .frame
                    .as_ref()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let site = frame
                    .call_returns
                    .binary_search_by_key(&resume, |site| site.resume)
                    .map_err(|_| SimulatorErrorCode::InternalError)?;
                let activation = &mut self.process_state.activations[process];
                let calls = &mut activation.calls;
                if calls.len() >= celox_design::MAX_CALL_DEPTH {
                    return Err(SimulatorErrorCode::Runtime {
                        message: format!(
                            "calls nested deeper than {}",
                            celox_design::MAX_CALL_DEPTH
                        ),
                        signals: Vec::new(),
                    }
                    .into());
                }
                let mut call = ActivationCall {
                    resume,
                    shadowed: vec![],
                };
                call.bind_references(
                    backend,
                    &frame.locals,
                    &mut activation.locals,
                    &mut self.live_locals[process],
                    &mut self.process_state.cells,
                    &frame.call_returns[site].references,
                )?;
                calls.push(call);
            }
            ProcessStatus::ReturnCall => {
                let resume = self.process_state.activations[process]
                    .calls
                    .last()
                    .ok_or(SimulatorErrorCode::InternalError)?
                    .resume;
                backend.set(self.model.processes[process].resume, resume);
            }
            ProcessStatus::LeaveCall => {
                self.leave_call(backend, process)?;
            }
            ProcessStatus::Local => {
                let index = backend.get_as::<u64>(self.model.processes[process].delay) as usize;
                self.allocate_local(backend, process, index)?;
            }
            _ => return Err(SimulatorErrorCode::InternalError.into()),
        }
        Ok(())
    }

    fn leave_call(&mut self, backend: &mut B, process: usize) -> Result<(), Halt> {
        let activation = &mut self.process_state.activations[process];
        let call = activation
            .calls
            .pop()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let frame = self.model.processes[process]
            .frame
            .as_ref()
            .ok_or(SimulatorErrorCode::InternalError)?;
        for (index, previous) in call.shadowed {
            if let Some(old) = previous {
                write(backend, frame.locals[index], &self.process_state.cells[old]);
            }
            self.live_locals[process].bind(&mut activation.locals, index, previous);
        }
        Ok(())
    }

    /// Restore control at the watched call, before entering the callee.
    /// The block's generation check there takes the exit. Keep all changes
    /// to the caller's storage, including writes made through references.
    pub(super) fn abandon_block_call(
        &mut self,
        process: usize,
        call: &BlockCall,
    ) -> Result<(), Halt> {
        let activation = &mut self.process_state.activations[process];
        while activation.calls.len() > call.depth {
            let frame = activation.calls.pop().expect("a deeper activation");
            for (slot, cell) in frame.shadowed {
                self.live_locals[process].bind(&mut activation.locals, slot, cell);
            }
        }
        if activation.calls.len() != call.depth
            || !activation.private.set_value_of(
                self.model.processes[process].resume,
                &(call.resume.into(), 0u8.into()),
            )
        {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        if let Some((offset, point)) = call.unit {
            let saved = self
                .process_state
                .call_stacks
                .get_mut(&process)
                .filter(|saved| saved.stack.len() >= call.top)
                .ok_or(SimulatorErrorCode::InternalError)?;
            saved.stack.truncate(call.top);
            saved.resume = call.resume;
            let slot = saved
                .stack
                .get_mut(offset..)
                .and_then(|tail| tail.get_mut(..UNIT_RESUME_BYTES))
                .ok_or(SimulatorErrorCode::InternalError)?;
            slot.copy_from_slice(&point.to_le_bytes()[..UNIT_RESUME_BYTES]);
        } else {
            self.process_state.call_stacks.remove(&process);
        }
        Ok(())
    }

    pub(super) fn fork_activation(
        &mut self,
        backend: &mut B,
        process: usize,
        encoded: u64,
        arm: bool,
    ) -> Result<bool, Halt> {
        // Join code 3 is a `join_none` whose children are processes of the
        // analysis (`celox_frontend_core::process::fork_mode`): the sampler
        // of a covergroup instance a procedure constructs (19.3). They draw
        // no seed from the forking process (18.14.1) and are no children of
        // it, which its `wait fork`, `disable fork` and `kill()` do not see
        // (9.6.1, 9.6.3, 9.7).
        let (join, unseeded) = match (encoded >> 32) & 0b11 {
            0 => (ForkJoin::All, false),
            1 => (ForkJoin::Any, false),
            2 => (ForkJoin::None, false),
            _ => (ForkJoin::None, true),
        };
        // A function called by a declaration initializer may fork a
        // background process only from an initial or always procedure
        // (IEEE 1800-2023 13.4.4), checked when it forks.
        if !unseeded && self.model.processes[process].kind == celox_design::ProcessKind::Initializer
        {
            return Err(SimulatorErrorCode::Runtime {
                message: "background process scheduled by a declaration initializer; IEEE \
                          1800-2023 13.4.4 requires an initial/always process"
                    .into(),
                signals: Vec::new(),
            }
            .into());
        }
        if !unseeded && self.model.processes[process].assertion {
            return Err(assertion_action_fork());
        }
        let resume_slot = self.model.processes[process].resume;
        let parent = if resume_slot.width > celox_design::PROCESS_RESUME_WIDTH {
            backend.get_as::<u64>(resume_slot)
        } else {
            0
        };
        let first = celox_design::process_fork_first(encoded, parent, resume_slot.width)
            .ok_or(SimulatorErrorCode::InternalError)? as usize;
        let count = ((encoded >> 16) & 0xffff) as usize;
        if arm && (!unseeded || count != 1) {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        // A fork of a function unit the process is suspended inside: each
        // child continues the call the kernel is suspended in, through a
        // copy of the parent's frames whose forking unit resumes at the
        // child's entry (see `celox_design::PROCESS_FORK_RESUME_SHIFT`).
        let unit_resume = (encoded >> celox_design::PROCESS_FORK_RESUME_SHIFT) as usize;
        let frames = if unit_resume == 0 {
            None
        } else {
            let slot = self.model.processes[process]
                .call_top
                .ok_or(SimulatorErrorCode::InternalError)?;
            let top: u32 = backend.get_as(slot);
            if unit_resume + UNIT_RESUME_BYTES > top as usize {
                return Err(SimulatorErrorCode::InternalError.into());
            }
            let mut stack = Vec::with_capacity(top as usize);
            backend.save_call_stack(top as usize, &mut stack);
            let resume = backend.get_as::<u64>(self.model.processes[process].resume);
            Some((stack, resume))
        };
        self.save_activation(backend, process);
        let frame = self.model.processes[process]
            .frame
            .as_ref()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let layout = self.process_state.activations[process]
            .private
            .layout()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let resume = layout
            .index_of(self.model.processes[process].resume)
            .ok_or(SimulatorErrorCode::InternalError)?;
        let status = layout
            .index_of(self.model.processes[process].status)
            .ok_or(SimulatorErrorCode::InternalError)?;
        let random_slot = frame.random;
        let random = layout
            .index_of(random_slot)
            .ok_or(SimulatorErrorCode::InternalError)?;
        let raw = backend.get_as::<u64>(random_slot);
        let mut seed = if raw == 0 { frame.seed } else { raw as u32 };
        let mut children = Vec::with_capacity(count);
        for entry in first..first + count {
            let mut child = self.process_state.activations[process].clone();
            // A child of the analysis keeps the generator state of the
            // parent, which it does not draw from.
            if !unseeded {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                child
                    .private
                    .set(random, &((u64::from(seed) | (1 << 32)).into(), 0u8.into()));
            }
            // A branch starts inside the same suspended invocations. Keep
            // their return IDs even for a detached child. Completion drops
            // the chain, while a tier transfer needs it for the branch PC.
            child.control = if unseeded {
                ProcessControl::default()
            } else {
                child.control.branch()
            };
            child.live = true;
            // Linked below, by `set_parent`.
            child.parent = None;
            child.pending.clear();
            child.join = None;
            if frames.is_none() {
                child
                    .private
                    .set(resume, &((entry as u64).into(), 0u8.into()));
            }
            child.private.set(status, &(0u8.into(), 0u8.into()));
            let id = match self.take_reusable_activation() {
                Some(id) => {
                    self.set_parent(id, None);
                    self.process_state.activations[id] = child;
                    self.live_locals[id] = self.live_locals[process].clone();
                    self.model.processes[id] = self.model.processes[process].clone();
                    id
                }
                None => {
                    self.process_state.activations.push(child);
                    self.activation_children.push(0);
                    self.live_locals.push(self.live_locals[process].clone());
                    self.model
                        .processes
                        .push(self.model.processes[process].clone());
                    self.process_state.activations.len() - 1
                }
            };
            self.process_state.activations[id].control.spawn_order = self
                .queues
                .spawn(id)
                .ok_or(SimulatorErrorCode::InternalError)?;
            self.set_parent(id, (!unseeded).then_some(process));
            if let Some((stack, resume)) = &frames {
                let mut stack = stack.clone();
                stack[unit_resume..unit_resume + UNIT_RESUME_BYTES]
                    .copy_from_slice(&(entry as u64).to_le_bytes()[..UNIT_RESUME_BYTES]);
                self.process_state.call_stacks.insert(
                    id,
                    super::SavedCalls {
                        resume: *resume,
                        stack,
                    },
                );
            } else {
                self.process_state.call_stacks.remove(&id);
            }
            children.push(id);
        }
        if count != 0 && !unseeded {
            backend.set(random_slot, u64::from(seed) | (1 << 32));
        }
        if arm {
            self.process_state.nba_observers.extend(&children);
            if self.model.processes[process].kind == celox_design::ProcessKind::Initializer {
                // Static initializers run to completion before time zero.
                // Start their observers with the other generated processes
                // when the declaration finishes, before ordinary initials.
                self.process_state.activations[process]
                    .pending
                    .extend(children);
                return Ok(true);
            }
            // The observer must establish its first baseline before the
            // issuer's next statement can trigger the event (9.4.5).
            // This scheduling boundary does not release join_none children.
            for id in std::iter::once(process).chain(children.into_iter().rev()) {
                self.spawned.push_front(id);
                wake_in_region(&self.model.processes, &mut self.queues, id);
            }
            return Ok(false);
        }
        self.process_state.activations[process]
            .pending
            .extend(&children);
        if join == ForkJoin::None || children.is_empty() {
            return Ok(true);
        }
        self.process_state.activations[process].join = Some((join, children));
        Ok(false)
    }

    /// A real HDL suspension or termination starts the children created since
    /// the last such boundary. Host requests, NBA staging and budget yields do not.
    pub(super) fn release_children(&mut self, process: usize) {
        if self.process_state.activations.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.process_state.activations[process].pending);
        // They start now, before the processes ready already (see
        // `Self::next_spawned`).
        for &child in pending.iter().rev() {
            self.spawned.push_front(child);
        }
        for child in pending {
            wake_in_region(&self.model.processes, &mut self.queues, child);
        }
    }

    /// Only immediate, still-live children participate, even when an already
    /// completed child left running descendants (IEEE 1800-2023 9.6.1).
    pub(super) fn wait_for_children(&mut self, process: usize) -> bool {
        let children: Vec<_> = self
            .process_state
            .activations
            .iter()
            .enumerate()
            .filter_map(|(id, activation)| {
                (activation.live && activation.parent == Some(process)).then_some(id)
            })
            .collect();
        if children.is_empty() {
            return true;
        }
        self.process_state.activations[process].join = Some((ForkJoin::All, children));
        false
    }

    /// Follow ancestry through completed parents too (IEEE 1800-2023 9.6.3).
    /// Remove scheduler entries before releasing IDs for reuse.
    pub(super) fn disable_children(&mut self, process: usize) -> Vec<usize> {
        if self.process_state.activations.is_empty() {
            return Vec::new();
        }
        let mut cancelled = vec![false; self.process_state.activations.len()];
        let mut pending = vec![process];
        while let Some(parent) = pending.pop() {
            for (id, activation) in self.process_state.activations.iter().enumerate() {
                if activation.parent == Some(parent) && !cancelled[id] {
                    cancelled[id] = true;
                    pending.push(id);
                }
            }
        }
        self.cancel_activations(&cancelled)
    }

    /// Retire a set of branches together and release their waits before
    /// any of the activation slots can be reused. A task disable can
    /// leave a parent waiting for children from an earlier fork.
    pub(super) fn cancel_activations(&mut self, cancelled: &[bool]) -> Vec<usize> {
        let live_cancelled: Vec<usize> = cancelled
            .iter()
            .enumerate()
            .filter_map(|(id, &cancelled)| {
                (cancelled && self.process_state.activations[id].live).then_some(id)
            })
            .collect();
        let state = &mut self.process_state;
        for (id, activation) in state.activations.iter_mut().enumerate() {
            activation.pending.retain(|&child| !cancelled[child]);
            if cancelled[id] {
                activation.control.killed |= activation.live;
                activation.control.suspended = None;
                activation.control.awaiting = None;
                activation.live = false;
                activation.join = None;
                self.sampled_waiters.remove(&id);
                state.waiters.remove(id);
                self.queues.ready.remove(&id);
                state.deferred_ready.remove(&id);
                self.queues.reactive.remove(&id);
                self.queues.observed.remove(&id);
                state.inactive.remove(&id);
                state.re_inactive.remove(&id);
            } else if activation.live
                && let Some((join, children)) = &mut activation.join
            {
                let before = children.len();
                children.retain(|&child| !cancelled[child]);
                if before != children.len() && (*join == ForkJoin::Any || children.is_empty()) {
                    activation.join = None;
                    if let Some(held) = &mut activation.control.suspended {
                        held.runnable = true;
                    } else {
                        wake_in_region(&self.model.processes, &mut self.queues, id);
                    }
                }
            }
        }
        self.process_wakeups
            .retain(|std::cmp::Reverse((_, id))| !cancelled[*id]);
        // Already captured NBA values are independent scheduler work.
        let ids: Vec<usize> = cancelled
            .iter()
            .enumerate()
            .filter_map(|(id, &cancelled)| cancelled.then_some(id))
            .collect();
        for &id in &ids {
            self.retire_activation(id);
        }
        self.release_for_reuse(&ids, true);
        for &id in &live_cancelled {
            self.process_changed(id);
        }
        live_cancelled
    }

    pub(super) fn end_activation(&mut self, process: usize) {
        if self.process_state.activations.is_empty()
            || self.model.processes[process].frame.is_none()
        {
            return;
        }
        self.process_state.activations[process].live = false;
        self.release_for_reuse(&[process], false);
        if let Some(parent) = self.process_state.activations[process].parent {
            let parent = &mut self.process_state.activations[parent];
            if let Some((join, children)) = &mut parent.join {
                let member = children.contains(&process);
                children.retain(|&child| child != process);
                if member && (*join == ForkJoin::Any || children.is_empty()) {
                    parent.join = None;
                    let id = self.process_state.activations[process].parent.unwrap();
                    let state = &mut self.process_state;
                    if state.activations[id].live
                        && state.activations[id].control.suspended.is_none()
                    {
                        wake_in_region(&self.model.processes, &mut self.queues, id);
                    }
                }
            }
        }
    }

    pub(super) fn retire_activation(&mut self, process: usize) {
        if self
            .process_state
            .activations
            .get(process)
            .is_some_and(|activation| !activation.live)
        {
            self.cancel_semaphore_wait(process);
            self.cancel_mailbox_wait(process);
            self.process_state.call_stacks.remove(&process);
        }
        let mut next = Some(process);
        while let Some(id) = next {
            let has_children = self
                .activation_children
                .get(id)
                .is_some_and(|&count| count > 0);
            let Some(activation) = self.process_state.activations.get_mut(id) else {
                break;
            };
            if activation.live {
                break;
            }
            if activation.control.exposed
                && let Some(frame) = &self.model.processes[id].frame
                && let Some(value) = activation.private.value_of(frame.random)
            {
                activation.control.random =
                    Some(value.0.to_u64_digits().first().copied().unwrap_or(0));
            }
            activation.private.clear();
            // Reusing this slot installs a fresh child from its parent.
            // The old frame's storage cannot be reused, even when the
            // retired parent's identity must outlive it for a join.
            activation.calls = Vec::new();
            activation.locals = Vec::new();
            self.live_locals[id] = LiveLocals::default();
            if has_children {
                break;
            }
            next = activation.parent;
            self.set_parent(id, None);
        }
    }

    fn collect_activation_cells(&mut self) {
        let state = &mut self.process_state;
        let mut mapping = vec![None; state.cells.len()];
        let mut cells = Vec::new();
        for activation in &mut state.activations {
            let outer = activation
                .calls
                .iter_mut()
                .flat_map(|c| c.shadowed.iter_mut().filter_map(|(_, c)| c.as_mut()));
            for cell in activation.locals.iter_mut().flatten().chain(outer) {
                let new = *mapping[*cell].get_or_insert_with(|| {
                    cells.push(state.cells[*cell].clone());
                    cells.len() - 1
                });
                *cell = new;
            }
        }
        state.cells = cells;
    }

    /// The schedule owns all suspended values between collections. Walk
    /// them on demand. Explicit requests, including restoration, always
    /// rebuild the host's roots.
    pub(super) fn retain_timed_roots<E: super::SimulationExecutor<Backend = B>>(
        &self,
        executor: &mut E,
    ) {
        if executor.needs_timed_process_roots() {
            self.retain_activation_roots(executor);
        }
    }

    /// Keep heap handles stored outside the backend memory alive at host safepoints.
    pub fn retain_activation_roots<E: super::SimulationExecutor<Backend = B>>(
        &self,
        executor: &mut E,
    ) {
        let activations = &self.process_state.activations;
        let roots = self
            .frame_kernels
            .iter()
            .copied()
            .take_while(|&id| id < activations.len());
        executor.retain_live_process_values(|host, visit| {
            for id in roots.chain(self.kernel_count..activations.len()) {
                let activation = &activations[id];
                if activation.live
                    && let Some(frame) = &self.model.processes[id].frame
                {
                    activation.visit_roots(
                        frame,
                        &self.process_state.cells,
                        |slot| host.needs_process_value(slot),
                        visit,
                    );
                }
            }
        });
        let state = &self.process_state;
        executor.retain_queued_nbas(
            state
                .nba_queue
                .iter()
                .chain(&state.re_nba_queue)
                .chain(
                    state
                        .delayed_nba
                        .values()
                        .flatten()
                        .map(|(_, update)| update),
                )
                .chain(
                    state
                        .nba_events
                        .iter()
                        .chain(state.delayed_events.values().flatten())
                        .flat_map(|event| &event.preceding),
                ),
        );
        if !self.process_state.call_stacks.is_empty() {
            let stacks: Vec<_> = self
                .process_state
                .call_stacks
                .iter()
                .map(|(&process, saved)| {
                    let kernel = self
                        .process_state
                        .activations
                        .get(process)
                        .map_or(process, |activation| activation.kernel);
                    (kernel, saved)
                })
                .collect();
            executor.retain_call_stacks(&stacks);
        }
    }

    /// Whether spawned activation `id` may be reused for a new child: it
    /// ended, no process handle refers to it (IEEE 1800-2023 9.7), and no
    /// activation names it as its parent.
    fn activation_reusable(&self, id: usize) -> bool {
        self.process_state
            .activations
            .get(id)
            .is_some_and(|activation| {
                !activation.live
                    && !activation.control.exposed
                    // A killed compiler-owned activation may still be
                    // named by its armed variable, which its trailing
                    // disarm never ran to clear: reusing its slot could
                    // let that stale handle kill an unrelated process.
                    // One that finished normally disarmed itself first.
                    && !(activation.control.internal && activation.control.killed)
            })
            && self.activation_children.get(id) == Some(&0)
    }

    /// Clear every registration that names the ended activations `ids`, and
    /// offer each that may be reused for a new child: the only way an
    /// activation reaches [`Self::take_reusable_activation`], so that a
    /// reused one inherits nothing of the one before. `killed` when they
    /// ended before running to their end (`disable`, `$exit`), which may
    /// leave them queued or waiting anywhere.
    pub(super) fn release_for_reuse(&mut self, ids: &[usize], killed: bool) {
        if killed {
            let released: fxhash::FxHashSet<usize> = ids.iter().copied().collect();
            self.process_wakeups
                .retain(|Reverse((_, id))| !released.contains(id));
            self.spawned.retain(|id| !released.contains(id));
        }
        for &id in ids {
            if self
                .process_state
                .activations
                .get(id)
                .is_none_or(|activation| activation.live)
            {
                continue;
            }
            let state = &mut self.process_state;
            self.sampled_waiters.remove(&id);
            state.nba_observers.retain(|&observer| observer != id);
            state.waiters.remove(id);
            self.queues.ready.remove(&id);
            state.deferred_ready.remove(&id);
            state.inactive.remove(&id);
            self.queues.reactive.remove(&id);
            self.queues.observed.remove(&id);
            state.re_inactive.remove(&id);
            state.call_stacks.remove(&id);
            state.cancel_event_waits(id);
            if self.continued == Some(id) {
                self.continued = None;
            }
            self.slot_resumed.retain(|&resumed| resumed != id);
            self.cancel_semaphore_wait(id);
            self.cancel_mailbox_wait(id);
            if id >= self.kernel_count && self.activation_reusable(id) {
                self.reusable_activations.push(Reverse(id));
            }
        }
    }

    /// Offer activation `id` for reuse if it may be, now that no process
    /// handle names it: its registrations were cleared when it ended (see
    /// [`Self::release_for_reuse`]).
    pub(super) fn offer_ended_activation(&mut self, id: usize) {
        if id >= self.kernel_count && self.activation_reusable(id) {
            self.reusable_activations.push(Reverse(id));
        }
    }

    /// The smallest reusable activation, if any. Every activation that is
    /// reusable was offered when it became so; an offered one that no longer
    /// is, or was taken already, is dropped.
    fn take_reusable_activation(&mut self) -> Option<usize> {
        while let Some(Reverse(id)) = self.reusable_activations.pop() {
            if self.activation_reusable(id) {
                // A recount of every link costs a scan of the activations:
                // check the counts at every power of two reuses.
                self.reuses += 1;
                debug_assert!(
                    !self.reuses.is_power_of_two()
                        || self.activation_children == self.count_children(),
                    "the counts of children follow the parent links"
                );
                return Some(id);
            }
        }
        None
    }

    /// Link activation `id` to `parent`, or unlink it. The only place that
    /// changes a link once activations are counted, so each activation's
    /// count of children stays the number of links to it: unlinking the
    /// last child of an ended activation offers it for reuse.
    fn set_parent(&mut self, id: usize, parent: Option<usize>) {
        let previous = std::mem::replace(&mut self.process_state.activations[id].parent, parent);
        if previous == parent {
            return;
        }
        if let Some(previous) = previous {
            let count = &mut self.activation_children[previous];
            *count -= 1;
            if *count == 0 {
                self.release_for_reuse(&[previous], false);
            }
        }
        if let Some(parent) = parent {
            self.activation_children[parent] += 1;
        }
    }

    /// The number of activations linked to each activation as their parent.
    fn count_children(&self) -> Vec<u32> {
        let activations = &self.process_state.activations;
        let mut children = vec![0; activations.len()];
        for activation in activations {
            if let Some(count) = activation
                .parent
                .and_then(|parent| children.get_mut(parent))
            {
                *count += 1;
            }
        }
        children
    }

    /// Recount the children of the activations and offer every reusable one,
    /// after the activations were replaced by those of a saved state, where
    /// each ended one was released (see [`Self::release_for_reuse`]) before.
    pub(super) fn rebuild_activation_reuse(&mut self) {
        self.activation_children = self.count_children();
        self.live_locals = self
            .process_state
            .activations
            .iter()
            .map(|a| LiveLocals::from_slots(&a.locals))
            .collect();
        self.reusable_activations.clear();
        for id in self.kernel_count..self.process_state.activations.len() {
            if self.activation_reusable(id) {
                self.reusable_activations.push(Reverse(id));
            }
        }
    }

    pub(super) fn rebuild_activation_models(&mut self) {
        self.wait_scan.reset();
        self.quiet_counters.clear();
        self.model.processes.truncate(self.kernel_count);
        for index in 0..self.process_state.activations.len() {
            let kernel = self.process_state.activations[index].kernel;
            if index == self.model.processes.len() {
                self.model
                    .processes
                    .push(self.model.processes[kernel].clone());
            }
        }
        self.process_state
            .waiters
            .rebuild_observers(&self.model.processes, &mut self.sampled_waiters);
        self.rebuild_activation_reuse();
    }
}

/// Check, in a debug build, that `image` holds the values that reading
/// each of `slots` from the state memory of `backend` gives. An activation
/// that has not run keeps no image.
fn debug_assert_frame<B: SimBackend>(backend: &B, slots: &[SignalSlot], image: &FrameImage) {
    if cfg!(debug_assertions) && !image.is_empty() {
        for (index, &slot) in slots.iter().enumerate() {
            assert_eq!(
                image.get(index),
                Some(read(backend, slot)),
                "private slot {index} of a frame image"
            );
        }
    }
}

/// Waits repeatedly sample a few operands in kernels with many locals.
/// Resolve the position once per static kernel, including absent signals.
/// An activation can be recycled or rebind a local to a different cell.
#[derive(Default)]
pub(super) struct WaitLocals(fxhash::FxHashMap<(usize, SignalSlot), Option<usize>>);

/// The value of `signal` in the frame of activation `process`: a cell of
/// one of its locals, or one of its private slots, decoded.
pub(super) fn activation_value<'a>(
    cache: Option<&mut WaitLocals>,
    activations: &'a [Activation],
    cells: &'a [Value],
    refs: &crate::timing::ProcessRefs,
    process: usize,
    signal: SignalSlot,
) -> Option<std::borrow::Cow<'a, Value>> {
    let frame = refs.frame.as_ref()?;
    let activation = activations.get(process)?;
    let locate = || frame.locals.iter().position(|&slot| slot == signal);
    let position = match cache {
        Some(cache) if !frame.locals.is_empty() => *cache
            .0
            .entry((activation.kernel, signal))
            .or_insert_with(locate),
        _ => locate(),
    };
    if let Some(index) = position {
        return activation
            .locals
            .get(index)?
            .map(|cell| std::borrow::Cow::Borrowed(&cells[cell]));
    }
    activation
        .private
        .value_of(signal)
        .map(std::borrow::Cow::Owned)
}

/// Reusable backup for pure probe dispatch. Activations, including recycled
/// child IDs, always use the layout of their static kernel. Only the ranges
/// are cached. Every invocation snapshots the current state into one shared
/// buffer before installing the waiting activation.
#[derive(Default)]
pub(super) struct ProbeStorage {
    kernels: fxhash::FxHashMap<(usize, Option<u32>), ProbePlan>,
    bytes: Vec<u8>,
}

struct ProbePlan {
    backup: frame_image::ImageRuns,
    inputs: Option<ProbeInputs>,
}

#[derive(Default)]
struct ProbeInputs {
    locals: Vec<(usize, SignalSlot)>,
    private: Vec<SignalSlot>,
}

impl ProbePlan {
    fn new(
        refs: &crate::timing::ProcessRefs,
        frame: &celox_design::ProcessFrame<SignalSlot>,
        explicit: Option<&celox_design::ProcessEventProbe<SignalSlot>>,
        four_state: bool,
    ) -> Self {
        let mut slots = vec![refs.resume, refs.status, refs.delay];
        let inputs = if let Some(site) = explicit {
            slots.push(site.result);
            slots.extend_from_slice(&site.scratch);
            let mut inputs = ProbeInputs::default();
            let mut seen = fxhash::FxHashSet::default();
            for &signal in &site.inputs {
                if !seen.insert(signal) {
                    continue;
                }
                if let Some(index) = frame.locals.iter().position(|&s| s == signal) {
                    inputs.locals.push((index, signal));
                    slots.push(signal);
                }
                if frame.private.contains(&signal) {
                    inputs.private.push(signal);
                    slots.push(signal);
                }
            }
            Some(inputs)
        } else {
            slots.extend_from_slice(&frame.private);
            slots.extend_from_slice(&frame.locals);
            for site in &frame.event_probes {
                slots.push(site.result);
                slots.extend_from_slice(&site.scratch);
            }
            None
        };
        Self {
            backup: frame_image::ImageRuns::for_probe(slots, four_state),
            inputs,
        }
    }
}

/// Evaluate one pure dispatch entry without exposing another activation's
/// frame or committing any probe temporary back into its persistent state.
pub(super) fn event_probe<B: SimBackend>(
    storage: &mut ProbeStorage,
    backend: &mut B,
    refs: &crate::timing::ProcessRefs,
    activation: &Activation,
    cells: &[Value],
    probe: &celox_design::ProcessEventProbe<SignalSlot>,
) -> Result<Value, Halt> {
    let frame = refs
        .frame
        .as_ref()
        .ok_or(SimulatorErrorCode::InternalError)?;
    let explicit = backend.event_probe_has_explicit_access(activation.kernel, probe.resume);
    let key = (activation.kernel, explicit.then_some(probe.resume));
    let plan = storage.kernels.entry(key).or_insert_with(|| {
        ProbePlan::new(
            refs,
            frame,
            explicit.then_some(probe),
            backend.layout().four_state,
        )
    });
    let backup = &plan.backup;
    backup.save(backend, &mut storage.bytes);
    if let Some(inputs) = &plan.inputs {
        for &slot in &inputs.private {
            if let Some(value) = activation.private.value_of(slot) {
                write(backend, slot, &value);
            }
        }
        for &(index, slot) in &inputs.locals {
            if let Some(&Some(cell)) = activation.locals.get(index) {
                write(backend, slot, &cells[cell]);
            }
        }
    } else {
        activation.private.restore(backend);
        for (&slot, cell) in frame.locals.iter().zip(&activation.locals) {
            if let Some(cell) = cell {
                write(backend, slot, &cells[*cell]);
            }
        }
    }
    backend.set(refs.resume, probe.resume);
    let result = backend
        .run_process(activation.kernel)
        .map_err(Halt::from)
        .and_then(|()| {
            let status: u8 = backend.get_as(refs.status);
            if status != celox_design::ProcessStatus::EventProbe.code() {
                return Err(SimulatorErrorCode::Runtime {
                    message: "event-expression probe did not return through its pure entry".into(),
                    signals: Vec::new(),
                }
                .into());
            }
            Ok(read(backend, probe.result))
        });
    backup.restore(backend, &storage.bytes);
    result
}

#[cfg(test)]
mod tests;

/// The run-time error of a function called by a concurrent assertion's
/// action that forks a background process: neither the assertion's process
/// nor the final procedure that fails the pending attempts of a strong until
/// property is an initial or always procedure (IEEE 1800-2023 13.4.4). The
/// analyzer rejects the other forks of these processes.
pub(super) fn assertion_action_fork() -> Halt {
    SimulatorErrorCode::Runtime {
        message: "background process scheduled by a function called from a concurrent \
                  assertion action; IEEE 1800-2023 13.4.4 requires an initial/always process"
            .into(),
        signals: Vec::new(),
    }
    .into()
}

#[cfg(test)]
mod process_root_tests {
    use super::*;

    #[test]
    fn process_root_filter_keeps_frame_indices_and_cell_aliases() {
        let slot = |offset, width| SignalSlot {
            offset,
            width,
            is_4state: true,
            array_layout: None,
        };
        let a = slot(0, 32);
        let data = slot(8, 8192);
        let b = slot(2056, 32);
        let c = slot(2064, 32);
        let d = slot(2072, 32);
        let frame = celox_design::ProcessFrame {
            resume_count: 1,
            call_returns: Vec::new(),
            private: vec![a, data, b],
            locals: vec![c, a, b, d],
            random: a,
            seed: 0,
            starts_with_event_wait: false,
            event_probes: Vec::new(),
        };
        let value = |v: u32| -> Value { (v.into(), (v + 16).into()) };
        let mut active = Activation::root(0);
        active.private = FrameImage::from_values(
            &Arc::new(ImageLayout::new(&frame.private, true)),
            &[value(1), value(2), value(3)],
        );
        active.locals = vec![Some(0), Some(1), None, Some(0)];
        let cells = [value(4), value(5)];
        let collect = |active: &Activation| {
            let mut roots = Vec::new();
            active.visit_roots(&frame, &cells, |_| true, &mut |slot, v| {
                roots.push((slot, v.into_owned()));
            });
            roots
        };
        let mut roots = Vec::new();
        active.visit_roots(
            &frame,
            &cells,
            |slot| slot != data && slot != a,
            &mut |slot, v| {
                assert_eq!(matches!(v, Cow::Borrowed(_)), slot != b);
                roots.push((slot, v.into_owned()));
            },
        );
        assert_eq!(roots, [(b, value(3)), (c, value(4)), (d, value(4))]);
        let roots = collect(&active);
        assert_eq!(
            roots,
            [
                (a, value(1)),
                (data, value(2)),
                (b, value(3)),
                (c, value(4)),
                (a, value(5)),
                (d, value(4))
            ]
        );
        active.private.clear();
        let roots = collect(&active);
        assert_eq!(roots, [(c, value(4)), (a, value(5)), (d, value(4))]);
    }
}
