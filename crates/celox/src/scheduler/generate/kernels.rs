//! The process phase of a slot: the kernels that are ready run one at a time.
use super::*;

/// The instructions of a kernel's run from which it is a callee of its own
/// ([`Plan::kernel_run_unit`]).
const OUTLINED_RUN_INSTRUCTIONS: usize = 4096;

/// One process can return to the scheduler several times during its
/// activation. Use the same write boundary for each continuation and
/// for the final suspension.
struct KernelExit {
    status: RegisterId,
    exits: Vec<(Option<u64>, Option<u64>)>,
    full_scan: bool,
}

impl Plan<'_> {
    /// The head of a pass of the process phase: dispatch to the lowest ready
    /// kernel. Returns the block the pass ends at with no kernel ready, and the
    /// block each kernel runs in.
    pub(super) fn pick_kernel(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        pick: celox_sir::BlockId,
        internal_exit: celox_sir::BlockId,
    ) -> (celox_sir::BlockId, Vec<(usize, celox_sir::BlockId)>) {
        let &Slot {
            slots,
            assertions,
            reactive_entry,
            reactive_end,
            ..
        } = cx;
        // A pass of the process phase: the lowest ready kernel runs, and
        // the waits see its writes before the next one while kernels remain
        // ready (`run_ready`); then combinational logic settles.
        let normal = if cx.samples.is_empty() {
            pick
        } else {
            g.b.new_block()
        };
        g.b.switch_to_block(normal);
        let pass_end = g.b.new_block();
        let idle_region = if assertions {
            g.b.new_block()
        } else {
            pass_end
        };
        // Ordinals are dense in kernel order. Select the first nonempty
        // word, then use its lowest set bit as a word-local switch index.
        let mut kernels = self
            .kernels
            .iter()
            .enumerate()
            .filter(|(_, kernel)| kernel.is_some());
        let mut runs = Vec::new();
        for offset in (0..g.ready_bits).step_by(64) {
            let word = g.load_at(slots.ready, offset, 64);
            let empty = g.equals(word, 0);
            let chosen = g.b.new_block();
            let last = offset + 64 == g.ready_bits;
            let next = if last { idle_region } else { g.b.new_block() };
            g.b.seal_block(SIRTerminator::Branch {
                cond: empty,
                true_block: (next, Vec::new()),
                false_block: (chosen, Vec::new()),
            });
            g.b.switch_to_block(chosen);
            let lowest = g.b.alloc_bit(64, false);
            g.b.emit(SIRInstruction::Unary(
                lowest,
                UnaryOp::CountTrailingZeros,
                word,
            ));
            let selector = g.b.alloc_bit(8, false);
            g.b.emit(SIRInstruction::Slice(selector, lowest, 0, 8));
            let mut cases = Vec::new();
            for (bit, (index, _)) in kernels.by_ref().take(64).enumerate() {
                let run = g.b.new_block();
                cases.push(SIRSwitchCase {
                    value: bit.into(),
                    target: run,
                });
                runs.push((index, run));
            }
            g.b.seal_block(SIRTerminator::Switch {
                selector,
                cases,
                default: internal_exit,
            });
            if !last {
                g.b.switch_to_block(next);
            }
        }
        if assertions {
            g.b.switch_to_block(idle_region);
            let phase = g.load_at(
                slots.defer_limit_settle,
                celox_design::SCHEDULER_ASSERTION_PHASE_BIT,
                SCHEDULER_FLAG_WIDTH,
            );
            let active = g.equals(phase, 0);
            let late = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: active,
                true_block: (pass_end, Vec::new()),
                false_block: (late, Vec::new()),
            });
            g.b.switch_to_block(late);
            let observed = g.equals(phase, 1);
            g.b.seal_block(SIRTerminator::Branch {
                cond: observed,
                true_block: (reactive_entry.unwrap(), Vec::new()),
                false_block: (reactive_end.unwrap(), Vec::new()),
            });
            g.b.switch_to_block(reactive_end.unwrap());
            let active = g.constant(0, SCHEDULER_FLAG_WIDTH);
            g.store_at(
                slots.defer_limit_settle,
                celox_design::SCHEDULER_ASSERTION_PHASE_BIT,
                SCHEDULER_FLAG_WIDTH,
                active,
            );
            g.b.seal_block(SIRTerminator::Jump(pass_end, Vec::new()));
        }
        if !cx.samples.is_empty() {
            // Only the generated event comparison runs at the write.
            // It re-arms or defers the user continuation to Active, so
            // the issuing writer resumes before ordinary ready work.
            g.b.switch_to_block(pick);
            let mut dispatch = |index: usize, site: Option<usize>| {
                let process = &cx.schema.processes[index];
                let ordinal = cx.ordinals[index];
                let ready = g.load_at(slots.ready, ordinal, 1);
                let matches = if site.is_some() {
                    // A comparison that did not match rearmed the same
                    // site with Pending (ProcessKernelBuilder::wake_if).
                    let first = g.equals_at(process.status, ProcessStatus::Wait);
                    let again = g.equals_at(process.status, ProcessStatus::Pending);
                    g.binary(1, first, BinaryOp::Or, again)
                } else {
                    g.equals_at(process.status, ProcessStatus::PublishOutput)
                };
                let mut test = g.binary(1, ready, BinaryOp::And, matches);
                if let Some(site) = site {
                    let delay = g.load(process.delay, celox_design::PROCESS_DELAY_WIDTH);
                    let same = g.equals(delay, site as u64);
                    test = g.binary(1, test, BinaryOp::And, same);
                }
                let next = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: test,
                    true_block: (runs[ordinal].1, Vec::new()),
                    false_block: (next, Vec::new()),
                });
                g.b.switch_to_block(next);
            };
            for &(index, site) in cx.samples {
                dispatch(index, Some(site));
            }
            for &index in cx.publishers {
                dispatch(index, None);
            }
            g.b.seal_block(SIRTerminator::Jump(normal, Vec::new()));
        }
        (pass_end, runs)
    }

    /// The kernels of a pass: each runs in its block of `runs`, then the waits
    /// see its writes and the pass picks again.
    pub(super) fn run_kernels(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        guards: &mut Option<ordered::Guards>,
        runs: Vec<(usize, celox_sir::BlockId)>,
        time: RegisterId,
        pick: celox_sir::BlockId,
        finish_exit: celox_sir::BlockId,
        internal_exit: celox_sir::BlockId,
        updates: Option<u32>,
    ) {
        let &Slot { slots, schema, .. } = cx;
        let mut full_wait_check = None;
        let mut wait_continuations = vec![pick];
        // Bound the aggregate size as well as each run. Thousands of
        // small processes otherwise share one register allocator and
        // one memory-SSA graph for the entire scheduler loop.
        let mut remaining = OUTLINE_INSTRUCTIONS;
        // Where a run leaves the scheduler from its callee: the exit is set.
        let mut leave = None;
        for (index, run) in runs {
            let kernel = self.kernels[index].as_ref().expect("selected above");
            let process = &schema.processes[index];
            if updates.is_none()
                && let Some(unit) = self.kernel_run_unit(
                    g,
                    cx,
                    guards.is_some(),
                    index,
                    kernel,
                    process,
                    &mut remaining,
                )
            {
                g.b.switch_to_block(run);
                let previous = std::mem::replace(
                    &mut g.role,
                    format!("kernel run {}", profile::kernel_name(cx.program, index)),
                );
                let callee = g.add_callee(unit);
                g.call_callee(callee);
                g.role = previous;
                let exit = g.load(slots.exit, SCHEDULER_FLAG_WIDTH);
                let zero = g.constant(0, SCHEDULER_FLAG_WIDTH);
                let left = g.binary(1, exit, BinaryOp::Ne, zero);
                let leave = *leave.get_or_insert_with(|| g.b.new_block());
                g.b.seal_block(SIRTerminator::Branch {
                    cond: left,
                    true_block: (leave, Vec::new()),
                    false_block: (pick, Vec::new()),
                });
                continue;
            }
            let exit = self.run_kernel(
                g,
                cx,
                guards,
                index,
                run,
                pick,
                kernel,
                process,
                time,
                finish_exit,
                internal_exit,
                &mut full_wait_check,
                &mut wait_continuations,
            );
            self.suspend_kernel(
                g,
                cx,
                index,
                kernel,
                process,
                exit,
                time,
                pick,
                finish_exit,
                internal_exit,
                updates,
                &mut full_wait_check,
            );
        }
        self.full_wait_check(g, cx, full_wait_check, &wait_continuations, internal_exit);
        if let Some(leave) = leave {
            // The exit slot holds why (Finish or DelayOverflow from an outlined
            // kernel during the process phase).
            g.b.switch_to_block(leave);
            g.sync_event_copies_for_process_exit();
            g.b.seal_block(SIRTerminator::Return);
        }
    }

    /// Outline a kernel run when it reaches [`OUTLINED_RUN_INSTRUCTIONS`]
    /// or exceeds the remaining inline budget. Lower [`Self::run_kernel`] and
    /// [`Self::suspend_kernel`] with the work they share with the other
    /// kernels' runs done in it, the waits scanned after a host request or
    /// an opaque writer, and the slot's time read from its slot. It returns
    /// where the run picks again, or with the exit set where it leaves.
    fn kernel_run_unit(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        guarded: bool,
        index: usize,
        kernel: &Kernel,
        process: &celox_design::ProcessSlots<AbsoluteAddr>,
        remaining: &mut usize,
    ) -> Option<Unit> {
        let callees = g
            .outlined
            .as_ref()
            .is_some_and(|outlines| outlines.inline_budget.is_some());
        // A publication jumps to the scheduler's shared settle block.
        // Its continuation belongs to that unit's control-flow graph.
        if !callees
            || returns_status(
                &cx.program.sir.processes[index],
                process.status,
                ProcessStatus::PublishOutput,
            )
        {
            return None;
        }
        let inlined = g.inlined_instructions;
        let roles = g.block_roles.len();
        let unit = g.unit_leaving(true, |g| {
            let time = g.load(cx.slots.now, SCHEDULER_TIME_WIDTH);
            let mut guards = guarded.then(|| {
                ordered::Guards::new(g, self.service_function.expect("native budget guards"))
            });
            let finish_exit = g.exit_block(SchedulerExit::Finish);
            let internal_exit = g.exit_block(SchedulerExit::Internal);
            let pick = g.b.new_block();
            let run = g.b.new_block();
            g.b.seal_block(SIRTerminator::Jump(run, Vec::new()));
            let mut full_wait_check = None;
            let mut wait_continuations = vec![pick];
            let exit = self.run_kernel(
                g,
                cx,
                &mut guards,
                index,
                run,
                pick,
                kernel,
                process,
                time,
                finish_exit,
                internal_exit,
                &mut full_wait_check,
                &mut wait_continuations,
            );
            self.suspend_kernel(
                g,
                cx,
                index,
                kernel,
                process,
                exit,
                time,
                pick,
                finish_exit,
                internal_exit,
                None,
                &mut full_wait_check,
            );
            self.full_wait_check(g, cx, full_wait_check, &wait_continuations, internal_exit);
            g.b.switch_to_block(pick);
            g.b.seal_block(SIRTerminator::Return);
            if let Some(guards) = guards {
                guards.emit(g, internal_exit);
            }
        });
        // What the unit inlined is not the scheduler's.
        g.inlined_instructions = inlined;
        g.block_roles.truncate(roles);
        unit.filter(|unit| {
            let size = instructions(unit).take(OUTLINED_RUN_INSTRUCTIONS).count();
            if size == OUTLINED_RUN_INSTRUCTIONS || size > *remaining {
                // Generating without an inline budget puts this run back
                // in the scheduler, even if its body alone never reached
                // the per-unit budget in inline_body.
                g.outlined
                    .as_deref_mut()
                    .expect("budgeted kernel run")
                    .budgeted = true;
                return true;
            }
            *remaining -= size;
            false
        })
    }

    /// The scan of every wait after a host request or an opaque writer,
    /// shared by the runs that jump to `check`, which then continue where
    /// their continuation says.
    fn full_wait_check(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        full_wait_check: Option<celox_sir::BlockId>,
        wait_continuations: &[celox_sir::BlockId],
        internal_exit: celox_sir::BlockId,
    ) {
        let &Slot {
            slots,
            checks,
            assertions,
            ..
        } = cx;
        if let Some(check) = full_wait_check {
            g.b.switch_to_block(check);
            if assertions {
                let phase = g.load_at(
                    slots.defer_limit_settle,
                    celox_design::SCHEDULER_ASSERTION_PHASE_BIT,
                    SCHEDULER_FLAG_WIDTH,
                );
                let active = g.equals(phase, 0);
                let scan = g.b.new_block();
                let checked = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: active,
                    true_block: (scan, Vec::new()),
                    false_block: (checked, Vec::new()),
                });
                g.b.switch_to_block(scan);
                g.check_slot_waits(checks, false);
                g.b.seal_block(SIRTerminator::Jump(checked, Vec::new()));
                g.b.switch_to_block(checked);
            } else {
                g.check_slot_waits(checks, false);
            }
            g.dispatch_continuations(wait_continuations, internal_exit);
        }
    }

    /// Run kernel `index` in `run`, serving the host requests, checkpoints and
    /// queued nonblocking assignments it suspends for. Returns the status it
    /// suspended with.
    fn run_kernel(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        guards: &mut Option<ordered::Guards>,
        index: usize,
        run: celox_sir::BlockId,
        pick: celox_sir::BlockId,
        kernel: &Kernel,
        process: &celox_design::ProcessSlots<AbsoluteAddr>,
        time: RegisterId,
        finish_exit: celox_sir::BlockId,
        internal_exit: celox_sir::BlockId,
        full_wait_check: &mut Option<celox_sir::BlockId>,
        wait_continuations: &mut Vec<celox_sir::BlockId>,
    ) -> KernelExit {
        let &Slot {
            program,
            slots,
            ordinals,
            ..
        } = cx;
        g.b.switch_to_block(run);
        let clear = g.constant(0, 1);
        g.store_at(slots.ready, ordinals[index], 1, clear);
        let can_delay_inactive = self.inactive.iter().any(|&(process, _)| process == index);
        if can_delay_inactive && g.has_inactive_mask() {
            // An imported kernel can already be ready in Active.
            g.store_at(slots.timed, g.ready_bits + ordinals[index], 1, clear);
        }
        let current = g.constant(index as u64, SCHEDULER_TIME_WIDTH);
        g.store(slots.current, SCHEDULER_TIME_WIDTH, current);
        // Resuming a publisher completes the same charged activation.
        let resume_publication = cx.publishers.binary_search(&index).is_ok().then(|| {
            let resume = g.b.new_block();
            let start = g.b.new_block();
            let publish = g.equals_at(process.status, ProcessStatus::PublishOutput);
            g.b.seal_block(SIRTerminator::Branch {
                cond: publish,
                true_block: (resume, Vec::new()),
                false_block: (start, Vec::new()),
            });
            g.b.switch_to_block(start);
            resume
        });
        // The work budget bounds zero-time loops. A kernel that only
        // suspends for positive constant delays runs once in the slot it
        // is due in and cannot take part in one, so it is not charged.
        let budgeted = kernel.wait.is_some()
            || can_delay_inactive
            || shortest_delay(&program.sir.processes[index], process.delay) == 0;
        if self.cyclic && budgeted {
            if let Some(guards) = guards {
                guards.charge(
                    g,
                    index as u64,
                    crate::simulator::native_io::SCHEDULER_RUN,
                    time,
                );
            } else {
                g.service_call(
                    self.service_function.expect("native work-list services"),
                    index as u64,
                    crate::simulator::native_io::SCHEDULER_RUN,
                    time,
                    internal_exit,
                );
            }
        }
        let first_host = self
            .service_processes
            .contains(&index)
            .then(|| g.b.alloc_bit(64, false));
        let enter = match first_host {
            Some(first) => g.b.new_block_with(vec![first]),
            None => g.b.new_block(),
        };
        let enter_args = first_host
            .map(|_| vec![g.constant(1, 64)])
            .unwrap_or_default();
        g.b.seal_block(SIRTerminator::Jump(enter, enter_args));
        if let Some(resume) = resume_publication {
            g.b.switch_to_block(resume);
            let args = first_host
                .map(|_| vec![g.constant(0, 64)])
                .unwrap_or_default();
            g.b.seal_block(SIRTerminator::Jump(enter, args));
        }
        g.b.switch_to_block(enter);
        g.count(ActivationKind::Kernel, "runs", |program| {
            profile::kernel_name(program, index)
        });
        let before: Vec<_> = kernel
            .writes
            .iter()
            .map(|&event| g.level(&self.events[event]))
            .collect();
        let previous = std::mem::replace(
            &mut g.role,
            format!("kernel {}", profile::kernel_name(program, index)),
        );
        g.inline_writer(&program.sir.processes[index], finish_exit);
        g.role = previous;
        if !kernel.writes.is_empty() {
            // Capture every continuation, including returns to a host service.
            // A later continuation cannot erase an already observed pulse.
            let mut edges = g.load(slots.exit_arg, self.event_bits);
            for (&event, &was) in kernel.writes.iter().zip(&before) {
                let is = g.level(&self.events[event]);
                let edge = g.edge(&self.events[event], was, is);
                if g.profiling() {
                    let name = Generator::event_name(program, &self.events[event]);
                    g.count_if(ActivationKind::Kernel, "edges", edge, |program| {
                        format!("{} -> {name}", profile::kernel_name(program, index))
                    });
                }
                let bit = g.event_bit(edge, event);
                edges = g.binary(self.event_bits, edges, BinaryOp::Or, bit);
            }
            g.store(slots.exit_arg, self.event_bits, edges);
        }
        let status = g.load(process.status, celox_design::PROCESS_STATUS_WIDTH);
        let code = |status: ProcessStatus| u64::from(status.code());
        let unit = &program.sir.processes[index];
        let exits = returned_words(unit, process.status, process.delay);
        let service = self.service_processes.contains(&index);
        // A checkpoint only charges the work budget. An NBA capture writes
        // private queue slots. Publication checks the target's observers.
        // Preserve the phase guard in the shared scan for assertions, and
        // keep the full scan when a host request or call can write outside
        // the unit's explicit stores.
        let publishes =
            service && returns_status(unit, process.status, ProcessStatus::PublishOutput);
        let full_scan = instructions(unit).any(makes_extern_calls)
            || service
                && (cx.assertions
                    || exits.iter().any(|(status, _)| {
                        status.is_none_or(|s| s == code(ProcessStatus::HostRequest))
                    }));
        if service {
            let host = g.equals(status, code(ProcessStatus::HostRequest));
            let yielded = yielding_status(unit, process.status).then(|| {
                let checkpoint = g.equals(status, code(ProcessStatus::Yield));
                if publishes {
                    let publish = g.equals(status, code(ProcessStatus::PublishOutput));
                    g.binary(1, checkpoint, BinaryOp::Or, publish)
                } else {
                    checkpoint
                }
            });
            let mut service =
                yielded.map_or(host, |yielded| g.binary(1, host, BinaryOp::Or, yielded));
            let nba = self
                .nba_processes
                .contains(&index)
                .then(|| g.equals(status, code(ProcessStatus::Nba)));
            if let Some(nba) = nba {
                service = g.binary(1, service, BinaryOp::Or, nba);
            }
            let call = g.b.new_block();
            let returned = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: service,
                true_block: (call, Vec::new()),
                false_block: (returned, Vec::new()),
            });
            g.b.switch_to_block(call);
            let resume = g.b.new_block();
            if let (Some(nbas), Some(nba)) = (g.nbas, nba) {
                let capture = g.b.new_block();
                let host = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: nba,
                    true_block: (capture, Vec::new()),
                    false_block: (host, Vec::new()),
                });
                g.b.switch_to_block(capture);
                let site = g.load(process.delay, 64);
                nbas.capture(g, index, site);
                guards.as_mut().expect("native NBA budget guards").charge(
                    g,
                    index as u64,
                    crate::simulator::native_io::CHECKPOINT,
                    time,
                );
                g.b.seal_block(SIRTerminator::Jump(resume, Vec::new()));
                g.b.switch_to_block(host);
            }
            if let (Some(guards), Some(yielded)) = (&mut *guards, yielded) {
                let checkpoint = g.b.new_block();
                let host_call = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: yielded,
                    true_block: (checkpoint, Vec::new()),
                    false_block: (host_call, Vec::new()),
                });
                g.b.switch_to_block(checkpoint);
                guards.charge(
                    g,
                    index as u64,
                    crate::simulator::native_io::CHECKPOINT,
                    time,
                );
                g.b.seal_block(SIRTerminator::Jump(resume, Vec::new()));
                g.b.switch_to_block(host_call);
            }
            let current = g.constant(index as u64, 64);
            let request = g.load(process.delay, celox_design::PROCESS_DELAY_WIDTH);
            let request = if let Some(yielded) = yielded {
                let checkpoint = g.constant(crate::simulator::native_io::CHECKPOINT, 64);
                let selected = g.b.alloc_bit(64, false);
                g.b.emit(SIRInstruction::Mux(selected, yielded, checkpoint, request));
                selected
            } else {
                request
            };
            let request = if let Some(nba) = nba {
                let prefix = g.constant(crate::simulator::native_io::NBA_REQUEST, 64);
                let encoded = g.binary(64, request, BinaryOp::Or, prefix);
                let selected = g.b.alloc_bit(64, false);
                g.b.emit(SIRInstruction::Mux(selected, nba, encoded, request));
                selected
            } else {
                request
            };
            let result = g.b.alloc_bit(64, false);
            let context = g.load_at(
                slots.defer_limit_settle,
                celox_design::SCHEDULER_HOST_CONTEXT_BIT,
                64,
            );
            g.b.emit(SIRInstruction::ExternCall {
                dst: Some(result),
                func: self.service_function.expect("qualified native host call"),
                args: vec![
                    context,
                    current,
                    request,
                    time,
                    first_host.expect("a native host continuation"),
                ],
            });
            let ok = g.equals(result, 0);
            g.b.seal_block(SIRTerminator::Branch {
                cond: ok,
                true_block: (resume, Vec::new()),
                false_block: (internal_exit, Vec::new()),
            });
            g.b.switch_to_block(resume);
            // A write to an event expression's input must reach its
            // combinational proxy before the next statement can undo it.
            // Return through the same wait scan as a host continuation.
            if publishes && !cx.checks.is_empty() {
                let status = g.load(process.status, celox_design::PROCESS_STATUS_WIDTH);
                let publish = g.equals(status, code(ProcessStatus::PublishOutput));
                let settle = g.b.new_block();
                let check = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: publish,
                    true_block: (settle, Vec::new()),
                    false_block: (check, Vec::new()),
                });
                g.b.switch_to_block(settle);
                let settled = g.b.new_block();
                g.settle_then("process output: before event checks", settled);
                g.b.switch_to_block(settled);
                g.mark_event_copies_synced(false);
                g.check_slot_waits(cx.checks, true);
                if !cx.samples.is_empty() {
                    let ready = g.constant(1, 1);
                    g.store_at(slots.ready, ordinals[index], 1, ready);
                    g.b.seal_block(SIRTerminator::Jump(pick, Vec::new()));
                } else {
                    let resumed = g.constant(0, 64);
                    g.b.seal_block(SIRTerminator::Jump(enter, vec![resumed]));
                }
                g.b.switch_to_block(check);
            }
            // The reference observes the writes on either side of a host
            // request before continuing the same process. A direct call
            // keeps that boundary without leaving the native scheduler.
            if full_scan {
                let checked = g.b.new_block();
                wait_continuations.push(checked);
                let continuation = g.constant(wait_continuations.len() as u64, g.cont_bits);
                g.store(slots.cont, g.cont_bits, continuation);
                let check = *full_wait_check.get_or_insert_with(|| g.b.new_block());
                g.b.seal_block(SIRTerminator::Jump(check, Vec::new()));
                g.b.switch_to_block(checked);
            } else {
                g.check_waits_after_unit(cx.checks, unit, &cx.schema.time_slots);
            }
            let resumed = g.constant(0, 64);
            g.b.seal_block(SIRTerminator::Jump(enter, vec![resumed]));
            g.b.switch_to_block(returned);
        }
        KernelExit {
            status,
            exits,
            full_scan,
        }
    }

    /// What kernel `index` suspended with `status` for: it ends, queues for an
    /// assertion region, waits for its wake time or registers its wait; then
    /// the waits see its writes before the next kernel runs.
    fn suspend_kernel(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        index: usize,
        kernel: &Kernel,
        process: &celox_design::ProcessSlots<AbsoluteAddr>,
        exit: KernelExit,
        time: RegisterId,
        pick: celox_sir::BlockId,
        finish_exit: celox_sir::BlockId,
        internal_exit: celox_sir::BlockId,
        updates: Option<u32>,
        full_wait_check: &mut Option<celox_sir::BlockId>,
    ) {
        let &Slot {
            program,
            slots,
            schema,
            ordinals,
            checks,
            assertions,
            ..
        } = cx;
        let KernelExit {
            status,
            exits,
            full_scan,
        } = exit;
        let is_status = |g: &mut Generator<'_>, wanted: ProcessStatus| {
            let code = u64::from(wanted.code());
            if exits.iter().all(|(s, _)| s.is_some_and(|s| s != code)) {
                g.constant(0, 1)
            } else if exits.iter().all(|(s, _)| *s == Some(code)) {
                g.constant(1, 1)
            } else {
                g.equals(status, code)
            }
        };
        let finished = is_status(g, ProcessStatus::Finish);
        let not_finished = g.b.new_block();
        // A run that finishes the simulation made its updates all the
        // same.
        let finishes = match updates {
            Some(_) => g.b.new_block(),
            None => finish_exit,
        };
        g.b.seal_block(SIRTerminator::Branch {
            cond: finished,
            true_block: (finishes, Vec::new()),
            false_block: (not_finished, Vec::new()),
        });
        if let Some(service) = updates {
            g.b.switch_to_block(finishes);
            g.report_update(service, checks, &[], finish_exit, AfterWrites::Ended);
            g.b.seal_block(SIRTerminator::Jump(finish_exit, Vec::new()));
        }
        g.b.switch_to_block(not_finished);
        let resumed = g.b.new_block();
        let done = is_status(g, ProcessStatus::Done);
        let ended = g.b.new_block();
        let suspended = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: done,
            true_block: (ended, Vec::new()),
            false_block: (suspended, Vec::new()),
        });
        // A kernel woken by its edge no longer waits (`check_waits`);
        // one woken by its wake time does until it ends.
        g.b.switch_to_block(ended);
        if kernel.delays {
            let idle = g.constant(0, SCHEDULER_FLAG_WIDTH);
            g.store(slots.waiting[index], SCHEDULER_FLAG_WIDTH, idle);
            g.set_timed(ordinals[index], false);
        }
        g.b.seal_block(SIRTerminator::Jump(resumed, Vec::new()));

        g.b.switch_to_block(suspended);
        let queued_statuses = [
            ProcessStatus::AssertionObserved,
            ProcessStatus::AssertionReactive,
            ProcessStatus::DeferActive,
        ];
        let mut queued = None;
        for code in queued_statuses {
            if returns_status(&program.sir.processes[index], process.status, code) {
                let matches = g.equals(status, u64::from(code.code()));
                queued =
                    Some(queued.map_or(matches, |prior| g.binary(1, prior, BinaryOp::Or, matches)));
            }
        }
        if let Some(queued) = queued {
            let queue = g.b.new_block();
            let other = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: queued,
                true_block: (queue, Vec::new()),
                false_block: (other, Vec::new()),
            });
            g.b.switch_to_block(queue);
            if cx.deferred.contains(&index) && g.has_deferred_hint() {
                let pending = g.constant(1, SCHEDULER_FLAG_WIDTH);
                g.store_at(
                    slots.defer_limit_settle,
                    DEFERRED_ACTIVE_BIT,
                    SCHEDULER_FLAG_WIDTH,
                    pending,
                );
            }
            let idle = g.constant(0, SCHEDULER_FLAG_WIDTH);
            g.store(slots.waiting[index], SCHEDULER_FLAG_WIDTH, idle);
            if kernel.delays {
                g.set_timed(ordinals[index], false);
            }
            g.b.seal_block(SIRTerminator::Jump(resumed, Vec::new()));
            g.b.switch_to_block(other);
        }
        let edge_wait = match &kernel.wait {
            Some(wait) => {
                // A kernel runs at most once a slot when it stages
                // nonblocking assignments (see `Plan::new`), so a staged
                // site is never staged again before the NBA region and
                // the kernel never returns `Nba`.
                let waiting = is_status(g, ProcessStatus::Wait);
                let pending = is_status(g, ProcessStatus::Pending);
                let suspends = g.binary(1, waiting, BinaryOp::Or, pending);
                let block = g.b.new_block();
                Some((wait, suspends, block))
            }
            None => None,
        };
        if kernel.delays {
            let delay = is_status(g, ProcessStatus::Delay);
            let inactive = is_status(g, ProcessStatus::InactiveDelay);
            let delayed = g.binary(1, delay, BinaryOp::Or, inactive);
            let wait = g.b.new_block();
            let other = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: delayed,
                true_block: (wait, Vec::new()),
                false_block: (other, Vec::new()),
            });
            g.b.switch_to_block(wait);
            let mut amounts = exits
                .iter()
                .filter(|(code, _)| code.is_none_or(is_delay_code))
                .map(|(_, amount)| *amount);
            let amount = match amounts.next().flatten() {
                Some(value) if amounts.all(|amount| amount == Some(value)) => {
                    g.constant(value, celox_design::PROCESS_DELAY_WIDTH)
                }
                _ => g.load(process.delay, celox_design::PROCESS_DELAY_WIDTH),
            };
            let wake = g.binary(SCHEDULER_TIME_WIDTH, time, BinaryOp::Add, amount);
            let overflow = g.binary(1, wake, BinaryOp::LtU, time);
            let overflow_exit = g.exit_block(SchedulerExit::DelayOverflow);
            let in_range = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: overflow,
                true_block: (overflow_exit, Vec::new()),
                false_block: (in_range, Vec::new()),
            });
            g.b.switch_to_block(in_range);
            g.store(slots.wake[index], SCHEDULER_TIME_WIDTH, wake);
            // Restored Active work need not have an armed wakeup, even
            // for kernels that only delay. Each new delay arms its slot.
            let flag = g.constant(1, SCHEDULER_FLAG_WIDTH);
            g.store(slots.waiting[index], SCHEDULER_FLAG_WIDTH, flag);
            g.set_timed(ordinals[index], true);
            if g.has_inactive_mask() && self.inactive.iter().any(|&(process, _)| process == index) {
                // A computed positive delay resumes in Active at a future time.
                let zero = g.equals(amount, 0);
                let pending = g.binary(1, inactive, BinaryOp::And, zero);
                g.store_at(slots.timed, g.ready_bits + ordinals[index], 1, pending);
            }
            g.b.seal_block(SIRTerminator::Jump(resumed, Vec::new()));
            g.b.switch_to_block(other);
        }
        match edge_wait {
            None => {
                g.b.seal_block(SIRTerminator::Jump(internal_exit, Vec::new()));
            }
            Some((wait, suspends, block)) => {
                g.b.seal_block(SIRTerminator::Branch {
                    cond: suspends,
                    true_block: (block, Vec::new()),
                    false_block: (internal_exit, Vec::new()),
                });
                // It waits again: the edge is judged against the level
                // now (`register_waiter`).
                g.b.switch_to_block(block);
                let flag = g.constant(1, SCHEDULER_FLAG_WIDTH);
                g.store(slots.waiting[index], SCHEDULER_FLAG_WIDTH, flag);
                if let Some(deadline) = process.deadline {
                    // It also waits for the time its wait ends at, unless
                    // there is none. An earlier time is one that overflowed.
                    let timed = g.load_at(deadline, celox_design::PROCESS_DEADLINE_ARMED_BIT, 1);
                    let deadline = g.load(deadline, SCHEDULER_TIME_WIDTH);
                    let earlier = g.binary(1, deadline, BinaryOp::LtU, time);
                    let overflow = g.binary(1, timed, BinaryOp::And, earlier);
                    let overflow_exit = g.exit_block(SchedulerExit::DelayOverflow);
                    let in_range = g.b.new_block();
                    g.b.seal_block(SIRTerminator::Branch {
                        cond: overflow,
                        true_block: (overflow_exit, Vec::new()),
                        false_block: (in_range, Vec::new()),
                    });
                    g.b.switch_to_block(in_range);
                    g.store(slots.wake[index], SCHEDULER_TIME_WIDTH, deadline);
                    g.store_at(slots.timed, ordinals[index], 1, timed);
                } else if kernel.delays {
                    g.set_timed(ordinals[index], false);
                }
                g.register_wait(index, process.delay, wait, resumed, internal_exit);
            }
        }
        g.b.switch_to_block(resumed);
        if let Some(service) = updates {
            g.report_update(
                service,
                checks,
                &self.events,
                finish_exit,
                AfterWrites::Settled,
            );
        }
        if assertions {
            // Observed predicates all finish before any Reactive action;
            // design work produced by actions waits for the next Active pass.
            let phase = g.load_at(
                slots.defer_limit_settle,
                celox_design::SCHEDULER_ASSERTION_PHASE_BIT,
                SCHEDULER_FLAG_WIDTH,
            );
            let active = g.equals(phase, 0);
            let next = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: active,
                true_block: (next, Vec::new()),
                false_block: (pick, Vec::new()),
            });
            g.b.switch_to_block(next);
        }
        // Before the next run, the waits see this one's writes.
        let ready = g.load(slots.ready, g.ready_bits);
        let zero = g.constant(0, g.ready_bits);
        let more = g.binary(1, ready, BinaryOp::Ne, zero);
        let check = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: more,
            true_block: (check, Vec::new()),
            false_block: (pick, Vec::new()),
        });
        g.b.switch_to_block(check);
        if full_scan {
            // Every opaque writer needs the same scan and returns to
            // `pick`. Share its body: copying every wait after every
            // service process makes large assertion-heavy RTL quadratic.
            let continuation = g.constant(1, g.cont_bits);
            g.store(slots.cont, g.cont_bits, continuation);
            let check = *full_wait_check.get_or_insert_with(|| g.b.new_block());
            g.b.seal_block(SIRTerminator::Jump(check, Vec::new()));
        } else {
            g.check_waits_after_unit(checks, &program.sir.processes[index], &schema.time_slots);
            g.b.seal_block(SIRTerminator::Jump(pick, Vec::new()));
        }
    }
}
