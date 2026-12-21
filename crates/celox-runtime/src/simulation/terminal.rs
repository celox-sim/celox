//! Terminal procedures run sequentially, without scheduling another HDL event.

use celox_design::{HostRequestKind, ProcessKind, ProcessStatus};

use super::{SimulationExecutor, SimulationState};
use crate::{SimulatorErrorCode, backend::SimBackend, timing::Halt};

impl<B: SimBackend> SimulationState<B> {
    /// Finish once, running final procedures before flushing output and freezing.
    /// A `$stop` in a final procedure suspends this phase; the next step resumes it.
    pub fn finalize_terminal<E>(&mut self, executor: &mut E) -> Result<(), SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if self.finished {
            return Ok(());
        }
        self.stopped = false;
        if self.finalizing.is_none() {
            // An explicit host finish may replace a stopped ordinary round.
            self.suspended = None;
            self.host_pending = false;
            self.finalizing = Some(0);
            // No process suspended inside a call resumes after the end.
            self.process_state.call_stacks.clear();
        }
        let result = self.run_final_procedures(executor);
        if matches!(result, Err(Halt::Stop)) {
            self.stopped = true;
            return Ok(());
        }
        // Every final body belongs to one process. Retire its exposed identity
        // only after the entire final phase ends (including explicit $finish).
        for index in 0..self.model.processes.len() {
            if self.model.processes[index].kind == ProcessKind::Final {
                self.end_activation(index);
                self.retire_activation(index);
            }
        }
        // A failed final procedure or output flush cannot make termination resumable.
        self.finished = true;
        self.finalizing = None;
        self.process_state.call_stacks.clear();
        let output = self.finish_timed_boundary(executor, self.scheduler.time);
        // No process can resume after final procedures and terminal output.
        // Release shared automatic cells as well as their last materialized
        // values. A suspended task may still hold a class handle in both.
        // Keep private control slots and the activation graph for checkpoints.
        // A suspended caller also owns the cells hidden by each callee.
        // Even an empty frame can still have return points.
        for activation in &mut self.process_state.activations {
            activation.calls.clear();
            activation.locals.fill(None);
        }
        if !self.process_state.cells.is_empty() {
            self.process_state.cells.clear();
            let backend = executor.backend_mut();
            for process in &self.model.processes {
                if let Some(frame) = &process.frame {
                    for &slot in &frame.locals {
                        backend.set_four_state(slot, Default::default(), Default::default());
                    }
                }
            }
        }
        let frozen = executor.try_freeze();
        match result {
            Ok(()) | Err(Halt::Finish) => output.and(frozen),
            Err(Halt::Error(error)) => Err(error),
            Err(Halt::Stop) => unreachable!(),
        }
    }

    /// Explicitly end simulation at its current time. Merely exhausting currently
    /// scheduled work does not end an externally driven simulation.
    pub fn finish<E>(&mut self, executor: &mut E) -> Result<(), SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.finalize_terminal(executor)
    }

    /// The stable identity of the single process executing all final bodies.
    pub(super) fn final_process_identity(&self) -> Option<usize> {
        self.model
            .processes
            .iter()
            .position(|process| process.kind == ProcessKind::Final && process.frame.is_some())
    }

    fn save_final_activation(&mut self, backend: &B, index: usize) {
        self.save_activation(backend, index);
        let Some(identity) = self.final_process_identity() else {
            return;
        };
        let Some(frame) = &self.model.processes[index].frame else {
            return;
        };
        let random = backend.get_as::<u64>(frame.random);
        let shared = &mut self.process_state.activations[identity];
        shared.control.random = Some(random);
        // Keep the shared frame current so its retirement retains the phase's
        // latest RNG state even after its own body completed earlier.
        let frame = self.model.processes[identity].frame.as_ref().unwrap();
        shared
            .private
            .set_value_of(frame.random, &(random.into(), 0u8.into()));
    }

    fn run_final_procedures<E>(&mut self, executor: &mut E) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let mut returns = 0;
        while let Some(index) = self
            .finalizing
            .filter(|&index| index < self.model.processes.len())
        {
            if self.model.processes[index].kind != ProcessKind::Final {
                self.finalizing = Some(index + 1);
                continue;
            }
            let identity = self.final_process_identity();
            let kernel = self.restore_activation(executor.backend_mut(), index);
            if let (Some(identity), Some(frame)) = (identity, &self.model.processes[index].frame) {
                let seed = self.model.processes[identity].frame.as_ref().unwrap().seed;
                let random = self.process_state.activations[identity]
                    .control
                    .random
                    .unwrap_or(u64::from(seed) | (1 << 32));
                executor.backend_mut().set(frame.random, random);
            }
            // A stop inside a call keeps the frames, which other code may
            // overwrite before finalization continues.
            self.restore_call_stack(executor.backend_mut(), index);
            let run = executor.run_process(kernel);
            self.save_call_stack(executor.backend_mut(), index);
            run?;
            self.save_final_activation(executor.backend(), index);
            returns += 1;
            self.charge(returns, Some(index))?;
            let process = &self.model.processes[index];
            let status: u8 = executor.backend().get_as(process.status);
            match ProcessStatus::from_code(status) {
                Some(ProcessStatus::Done) => {
                    if Some(index) != identity {
                        self.end_activation(index);
                        self.retire_activation(index);
                    }
                    self.finalizing = Some(index + 1);
                }
                Some(ProcessStatus::Finish) => return Err(Halt::Finish),
                Some(ProcessStatus::Stop) => return Err(Halt::Stop),
                Some(ProcessStatus::Fork)
                    if (executor.backend().get_as::<u64>(process.delay) >> 32) & 0b11 == 2 =>
                {
                    if process.assertion {
                        return Err(super::activation::assertion_action_fork());
                    }
                    // A join_none child cannot start until its parent blocks or
                    // terminates (9.3.2). All finals share one nonblocking process,
                    // and no queued events run afterward (9.2.3). Resume only the
                    // parent; the kernel already recorded its continuation.
                }
                Some(
                    action @ (ProcessStatus::EnterCall
                    | ProcessStatus::ReturnCall
                    | ProcessStatus::LeaveCall
                    | ProcessStatus::Local),
                ) => {
                    self.advance_frame(executor.backend_mut(), index, action)?;
                }
                Some(ProcessStatus::HostRequest) => {
                    let encoded: u64 = executor.backend().get_as(process.delay);
                    let (kind, site) = HostRequestKind::decode(encoded)
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    let request =
                        celox_design::host_request_site(&process.host_requests, kind, site)
                            .ok_or(SimulatorErrorCode::InternalError)?;
                    if kind == HostRequestKind::Process {
                        let request = request.clone();
                        if !self.process_request(executor, self.scheduler.time, index, &request)? {
                            return Err(SimulatorErrorCode::Runtime {
                                message: "final procedure cannot suspend for HDL timing".into(),
                                signals: Vec::new(),
                            }
                            .into());
                        }
                    } else {
                        executor.host_request(request, self.scheduler.time)?;
                    }
                }
                // Yield is an implementation boundary, not an HDL timing control.
                // NBA events created by a final never run after termination (9.2.3).
                Some(
                    ProcessStatus::Yield
                    | ProcessStatus::PublishOutput
                    | ProcessStatus::Nba
                    | ProcessStatus::DisableFork,
                ) => {}
                _ => {
                    return Err(SimulatorErrorCode::Runtime {
                        message: "final procedure cannot suspend for HDL timing".into(),
                        signals: Vec::new(),
                    }
                    .into());
                }
            }
            self.save_final_activation(executor.backend(), index);
        }
        Ok(())
    }
}
