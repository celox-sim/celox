//! Postponed output and covergroup sampling, with no runnable HDL continuation.
use super::*;
use celox_design::{HostRequestKind, HostRequestSite, ProcessStatus};
use celox_runtime::Halt;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct StrobeCall {
    pub(super) site: usize,
    argument: Argument,
}

/// The one value captured at the triggering event. Only file arguments
/// participate in descriptor masking and cancellation on close.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Argument {
    None,
    File(u32),
    Receiver(u32),
}

fn coalesces<T>(site: &HostRequestSite<T>) -> bool {
    site.operation == 16 && site.strings.get(1).is_some_and(|tag| tag == "coalesce")
}

impl StrobeCall {
    pub(super) fn matches_monitor(&self, file: bool) -> bool {
        matches!(
            (self.argument, file),
            (Argument::None, false) | (Argument::File(_), true)
        )
    }

    pub(super) fn cancel_file(&mut self, descriptor: u32) -> bool {
        let Argument::File(fd) = self.argument else {
            return true;
        };
        if descriptor & 0x8000_0000 != 0 {
            if fd == descriptor || descriptor == 0x8000_0001 && fd & 0x8000_0000 == 0 {
                self.argument = Argument::File(if fd == descriptor { 0 } else { fd & !1 });
            }
        } else if fd & 0x8000_0000 == 0 {
            self.argument = Argument::File(fd & !descriptor);
        } else if fd == 0x8000_0001 && descriptor & 1 != 0 {
            self.argument = Argument::File(0);
        }
        self.argument != Argument::File(0)
    }
}

impl<B: SimBackend> Simulator<B> {
    pub(super) fn postponed_call(
        &self,
        site: &HostRequestSite<SignalSlot>,
    ) -> Result<StrobeCall, Halt> {
        let argument = if (site.operation == 18 || site.operation == 16 && !site.args.is_empty())
            && let Some(arg) = site.args.first()
        {
            let (value, mask) = self.backend.get_four_state(arg.id);
            if mask != BigUint::default() {
                if coalesces(site) {
                    return Err(RuntimeErrorCode::InternalError.into());
                }
                return Err(RuntimeErrorCode::Runtime {
                    message: format!(
                        "{} descriptor contains X or Z",
                        if site.operation == 18 {
                            "$fmonitor"
                        } else {
                            "$fstrobe"
                        }
                    ),
                    signals: Vec::new(),
                }
                .into());
            }
            let word = value.to_u32_digits().first().copied().unwrap_or(0);
            if coalesces(site) {
                Argument::Receiver(word)
            } else {
                Argument::File(word)
            }
        } else {
            Argument::None
        };
        let index = self
            .program
            .runtime_schema
            .host_request_sites
            .iter()
            .position(|candidate| {
                candidate.process == site.process
                    && candidate.kind == site.kind
                    && candidate.operation == site.operation
                    && candidate.strings == site.strings
            })
            .ok_or(RuntimeErrorCode::InternalError)?;
        Ok(StrobeCall {
            site: index,
            argument,
        })
    }

    pub(crate) fn queue_strobe(&mut self, site: &HostRequestSite<SignalSlot>) -> Result<(), Halt> {
        let call = self.postponed_call(site)?;
        let mut pending = self.pending_host_events.lock().unwrap();
        // Covergroup `type_option.strobe = 1` samples at most once per time slot
        // in the Postponed region (IEEE 1800-2023 19.3, Table 19-3), whereas
        // ordinary `$strobe` / `$fstrobe` calls execute once per invocation.
        if coalesces(site)
            && pending
                .strobes
                .iter()
                .any(|queued| queued.site == call.site && queued.argument == call.argument)
        {
            return Ok(());
        }
        pending.strobes.push(call);
        Ok(())
    }

    pub(crate) fn valid_strobe_calls(&self, calls: &[StrobeCall]) -> bool {
        calls.iter().all(|call| {
            self.program
                .runtime_schema
                .host_request_sites
                .get(call.site)
                .is_some_and(|site| {
                    site.kind == HostRequestKind::FileIo
                        && site.operation == 16
                        && match call.argument {
                            Argument::None => site.args.is_empty(),
                            Argument::Receiver(handle) => {
                                handle != 0 && coalesces(site) && site.args.len() == 1
                            }
                            Argument::File(_) => !coalesces(site) && site.args.len() == 1,
                        }
                })
        })
    }

    pub(crate) fn strobe_calls(&self) -> Vec<StrobeCall> {
        if !self.slot_end.postponed_output {
            return Vec::new();
        }
        self.pending_host_events.lock().unwrap().strobes.clone()
    }

    pub(crate) fn restore_strobe_calls(&mut self, calls: &[StrobeCall]) {
        if !self.slot_end.postponed_output {
            return;
        }
        self.pending_host_events.lock().unwrap().strobes = calls.to_vec();
    }

    pub(crate) fn cancel_file_strobes(&mut self, descriptor: u32) {
        let mut pending = self.pending_host_events.lock().unwrap();
        pending
            .strobes
            .retain_mut(|call| call.cancel_file(descriptor));
        pending
            .monitors
            .files
            .retain_mut(|monitor| monitor.call.cancel_file(descriptor));
    }

    pub(crate) fn run_strobes(&mut self, timestamp: u64) -> Result<(), Halt> {
        if !self.slot_end.postponed_output || self.frozen {
            return Ok(());
        }
        let calls = std::mem::take(&mut self.pending_host_events.lock().unwrap().strobes);
        for call in calls {
            self.run_postponed_call(call, timestamp)?;
        }
        self.run_monitors(timestamp)
    }

    pub(super) fn run_postponed_call(
        &mut self,
        call: StrobeCall,
        timestamp: u64,
    ) -> Result<(), Halt> {
        let site = self.program.runtime_schema.host_request_sites[call.site].clone();
        let process = site.process.index();
        let slots = self.program.runtime_schema.processes[process]
            .map(|address| self.backend.resolve_signal(&address));
        let saved: Vec<_> = slots
            .iter()
            .map(|signal| (*signal, self.backend.get_four_state(*signal)))
            .collect();
        let saved_arg = match call.argument {
            Argument::None => None,
            Argument::Receiver(value) | Argument::File(value) => {
                let arg = site.args.first().ok_or(RuntimeErrorCode::InternalError)?;
                let signal = self.backend.resolve_signal(&arg.id);
                let previous = self.backend.get_four_state(signal);
                self.backend.set(signal, value);
                Some((signal, previous))
            }
        };
        let resume: u32 = site.strings[0]
            .parse()
            .map_err(|_| RuntimeErrorCode::InternalError)?;
        self.backend.set(slots.resume, resume);
        let dirty = self.dirty;
        let result: Result<(), Halt> = (|| {
            loop {
                self.run_process_checked(process)?;
                match ProcessStatus::from_code(
                    self.backend
                        .get(slots.status)
                        .to_u32_digits()
                        .first()
                        .copied()
                        .unwrap_or(0) as u8,
                ) {
                    Some(ProcessStatus::EventProbe) => return Ok(()),
                    Some(ProcessStatus::HostRequest) => {
                        let word = self
                            .backend
                            .get(slots.delay)
                            .to_u64_digits()
                            .first()
                            .copied()
                            .unwrap_or(0);
                        let (kind, index) =
                            HostRequestKind::decode(word).ok_or(RuntimeErrorCode::InternalError)?;
                        let request = celox_design::host_request_site(
                            self.program
                                .runtime_schema
                                .host_request_sites
                                .iter()
                                .filter(|request| request.process.index() == process),
                            kind,
                            index,
                        )
                        .cloned()
                        .ok_or(RuntimeErrorCode::InternalError)?;
                        if kind != HostRequestKind::FileIo || !matches!(request.operation, 2 | 3) {
                            return Err(RuntimeErrorCode::InternalError.into());
                        }
                        let request = request.map(|address| self.backend.resolve_signal(&address));
                        self.run_file_io_request(&request, timestamp)?;
                    }
                    _ => return Err(RuntimeErrorCode::InternalError.into()),
                }
            }
        })();
        for (signal, (value, mask)) in saved.into_iter().chain(saved_arg) {
            self.backend.set_four_state(signal, value, mask);
        }
        self.dirty = dirty;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_file_does_not_cancel_a_covergroup_receiver() {
        let mut call = StrobeCall {
            site: 0,
            argument: Argument::Receiver(2),
        };
        assert!(call.cancel_file(2));
        assert!(call.cancel_file(0x8000_0001));
        assert!(matches!(call.argument, Argument::Receiver(2)));
        assert!(!call.matches_monitor(true));
        assert!(!call.matches_monitor(false));
    }

    #[test]
    fn pending_strobe_checkpoint_restores_output_and_preserves_control_slots() {
        let source = "module Top; timeunit 1ps; timeprecision 1ps; int value=1; initial begin $strobe(\"value=%0d\",value); #1; end endmodule";
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("pending_strobe.sv"))],
            "Top",
        )
        .build_interpreter()
        .unwrap();
        sim.run_until(0).unwrap();
        sim.drain_runtime_events();
        let core = &mut sim.simulator;
        let site = core
            .program
            .runtime_schema
            .host_request_sites
            .iter()
            .find(|site| site.kind == HostRequestKind::FileIo && site.operation == 16)
            .unwrap()
            .clone();
        let site = site.map(|address| core.backend.resolve_signal(&address));
        core.queue_strobe(&site).unwrap();
        let checkpoint = core.checkpoint().unwrap();
        let wire = postcard::to_allocvec(&checkpoint.persisted()).unwrap();
        let decoded: crate::simulator::checkpoint::PersistedCheckpoint =
            postcard::from_bytes(&wire).unwrap();
        let checkpoint = decoded.bind(core).unwrap();
        let slots = core.program.runtime_schema.processes[site.process.index()]
            .map(|address| core.backend.resolve_signal(&address));
        let values: Vec<_> = slots
            .iter()
            .map(|signal| core.backend.get(*signal))
            .collect();
        core.run_strobes(0).unwrap();
        assert_eq!(
            core.drain_runtime_events(),
            vec![crate::RuntimeEvent::Display {
                message: b"value=1".to_vec()
            }]
        );
        core.restore(&checkpoint).unwrap();
        core.run_strobes(0).unwrap();
        assert_eq!(
            core.drain_runtime_events(),
            vec![crate::RuntimeEvent::Display {
                message: b"value=1".to_vec()
            }]
        );
        assert_eq!(
            slots
                .iter()
                .map(|signal| core.backend.get(*signal))
                .collect::<Vec<_>>(),
            values
        );
        for bad in [
            serde_json::json!({"site":usize::MAX,"argument":"None"}),
            serde_json::json!({"site":core.program.runtime_schema.host_request_sites.iter().position(|site| site.kind==HostRequestKind::FileIo && site.operation==16).unwrap(),"argument":{"File":1}}),
        ] {
            let decoded: StrobeCall = serde_json::from_value(bad).unwrap();
            assert!(!core.valid_strobe_calls(&[decoded]));
        }
    }
}
