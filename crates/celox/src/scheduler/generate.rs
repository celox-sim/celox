//! Generating the scheduler unit of a [`Plan`]: the loop over the time slots.
mod fast_loop;
mod kernels;
mod slot_end;
mod slot_start;

use super::*;

/// What the phases of the slot loop share: the kernels and events of the
/// plan as the unit numbers them, and the blocks its regions meet at.
struct Slot<'a> {
    program: &'a LaidOutProgram,
    slots: &'a SchedulerSlots<AbsoluteAddr>,
    schema: &'a celox_design::RuntimeSchema<AbsoluteAddr>,
    /// See [`Plan::edged`].
    edged: &'a [usize],
    /// See [`Plan::tracked`].
    tracked: &'a [usize],
    /// The width of a mask of the host clocks.
    clock_bits: usize,
    /// The kernels that wait for edges, with their waits.
    waits: &'a [(usize, &'a Wait)],
    /// The kernels that delay, with the status slot of those that also wait.
    delays: &'a [(usize, Option<AbsoluteAddr>)],
    /// The bit of each kernel in the ready mask.
    ordinals: &'a [usize],
    checks: &'a [WaitCheck<'a>],
    /// Process and local site of each generated comparison that has to
    /// run before the next write, even in the same kernel activation.
    samples: &'a [(usize, usize)],
    publishers: &'a [usize],
    /// The kernels that suspend for the Observed region, for the Reactive
    /// region, and for another Active pass.
    observed: &'a [usize],
    reactive: &'a [usize],
    deferred: &'a [usize],
    /// Whether any kernel suspends for the Observed or Reactive region, and
    /// the blocks of those regions when one does.
    assertions: bool,
    observed_entry: Option<celox_sir::BlockId>,
    reactive_entry: Option<celox_sir::BlockId>,
    reactive_end: Option<celox_sir::BlockId>,
    slot_done: Option<celox_sir::BlockId>,
    /// Whether the unit takes host inputs through the native services.
    host_inputs: bool,
    /// The head of the slot loop.
    header: celox_sir::BlockId,
}

impl Plan<'_> {
    /// Each settle unit with the record counts the generated unit
    /// instruments into its copy of it (`Generator::inline_with_exit`), or
    /// `None` for one it runs as it is or one that may `$finish`. Only a
    /// compiled run reads the counts, and it clears them when it starts.
    pub(crate) fn settle_instrumentation(
        &self,
        program: &LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
    ) -> Vec<Option<Unit>> {
        let schema = &program.runtime.runtime_schema;
        let capacity = program.layout().runtime_event_capacity;
        let batch = capacity > 0
            && (!schema.runtime_event_sites.is_empty() || !self.service_processes.is_empty());
        let captures = self.observers.is_some();
        program
            .sir
            .updates
            .observe
            .iter()
            .map(|unit| {
                let finishes = !self.finish_sites.is_empty()
                    && (emits_finish(unit, &self.finish_sites)
                        || captures
                            && instructions(unit).any(|inst| {
                                matches!(inst,
                                SIRInstruction::CombCaptureEvent { site_id, .. }
                                    if self.finish_sites.contains(site_id))
                            }));
                let counts = batch
                    && instructions(unit).any(|inst| {
                        matches!(inst, SIRInstruction::RuntimeEvent { .. })
                            || captures && matches!(inst, SIRInstruction::CombCaptureEvent { .. })
                    });
                // A `$finish` flag would end a run that does not read it,
                // as a settle of the runtime's own loop: such a unit keeps
                // its instrumented copy.
                // Nor do units that capture combinational events, which
                // the runtime's own settles report.
                let captures_any = instructions(unit)
                    .any(|inst| matches!(inst, SIRInstruction::CombCaptureEvent { .. }));
                (counts && !finishes && !captures_any).then(|| {
                    Generator::instrument_records(unit, &self.finish_sites, slots, counts, captures)
                })
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn generate(
        &self,
        program: &LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
    ) -> Unit {
        self.generate_with_outlines(program, slots, None, 0)
    }

    #[cfg(any(hotspot_jit, test))]
    pub(super) fn generate_with_outlines(
        &self,
        program: &LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
        outlined: Option<&mut Outlines>,
        outline_base: u32,
    ) -> Unit {
        self.generate_profiled(program, slots, outlined, outline_base)
            .unit
    }

    /// On this simple path only input writes can dirty the settle. Both
    /// edges may sense the same clock, but the clock cannot be a data input.
    fn can_reuse_eager(&self, g: &Generator<'_>, cx: &Slot<'_>) -> bool {
        g.eager.is_some()
            && self.settle_reads.is_some()
            && !self.uses_waves()
            && self.incremental.is_none()
            && cx.schema.settle_partitions.is_none()
            && self.observers.is_none()
            && self.kernels.len() == 1
            && cx.waits.is_empty()
            && self.nba_processes.is_empty()
            && self.service_processes.is_empty()
            && cx.edged.first().is_some_and(|&first| {
                let clock = self.events[first].signal;
                !g.settle_reads(clock)
                    && cx.edged.iter().all(|&i| {
                        let event = &self.events[i];
                        event.clock && event.signal == clock
                    })
            })
    }

    /// Read `Heap::attention` (`has_fault() || should_collect()`) directly
    /// from memory via the state header's heap pointer so designs without
    /// deferred assertions incur no host call.
    pub(super) fn emit_heap_attention(g: &mut Generator<'_>) -> RegisterId {
        use celox_sir::native_memory::NativeMemoryOp as Memory;
        let heap_offset = g.constant(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET as u64, 64);
        let heap_ptr = g.native_load(Memory::ReadState, vec![heap_offset]);
        let attention_offset = g.constant(celox_heap::Heap::ATTENTION_OFFSET as u64, 64);
        let attention = g.native_load(Memory::ReadIndirect, vec![heap_ptr, attention_offset]);
        let zero = g.constant(0, 64);
        g.binary(1, attention, BinaryOp::Ne, zero)
    }

    /// Generate the scheduler unit and the activation counters it increments
    /// when the plan counts them ([`Plan::activation_profile`]).
    pub(super) fn generate_profiled(
        &self,
        program: &LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
        outlined: Option<&mut Outlines>,
        outline_base: u32,
    ) -> GeneratedUnit {
        let schema = &program.runtime.runtime_schema;
        let edged = self.edged();
        let tracked = self.tracked();
        let clock_bits = self.clocks.len().next_multiple_of(64).max(64);
        let mut b = Builder::new();
        let comb = b.new_block();
        let native_nbas: HashSet<_> = self
            .nba_processes
            .iter()
            .copied()
            .filter(|&index| self.kernels[index].is_some())
            .collect();
        // Both native backends implement the arena loads, stores and
        // service calls. Cross-codegen must not import host queues.
        let ordered_service = cfg!(hotspot_jit).then_some(self.service_function).flatten();
        let nbas = ordered_service
            .filter(|_| !schema.nba_sites.is_empty())
            .map(|service| nba::Sites::new(program, &native_nbas, service, &self.events));
        let mut g = Generator {
            inlined_instructions: 0,
            // The counters live in the arena the host context reaches.
            profile: (self.activation_profile && self.service_function.is_some())
                .then(profile::Counters::default),
            role: "scheduler".into(),
            block_roles: Vec::new(),
            wait_bodies: Some(HashMap::default()),
            scans: HashMap::default(),
            constant_block: None,
            constants: HashMap::default(),
            program,
            nbas: nbas.as_ref(),
            observers: self.observers.as_ref(),
            observer_service: self.service_function,
            outlined,
            outline_base,
            b,
            slots,
            finish_sites: &self.finish_sites,
            exits: Vec::new(),
            settle_reads: self.settle_reads.as_ref(),
            incremental: self.incremental.as_ref(),
            partitioned_glue: program
                .runtime
                .runtime_schema
                .settle_partitions
                .as_ref()
                .map(|_| (crate::settle::GlueMarker::new(program), HashSet::default())),
            shared: program.shared_storage(),
            settle_can_finish: false,
            comb,
            continuations: Vec::new(),
            eager: None,
            eager_continuations: Vec::new(),
            four_state: program
                .layout()
                .four_state
                .then_some(&program.layout().is_4states),
            event_bits: self.event_bits,
            ready_bits: self
                .kernels
                .iter()
                .flatten()
                .count()
                .next_multiple_of(64)
                .max(64),
            cont_bits: program.layout().widths[&slots.cont],
            event_batch: {
                let capacity = program.layout().runtime_event_capacity;
                (capacity > 0
                    && (!schema.runtime_event_sites.is_empty()
                        || !self.service_processes.is_empty()))
                .then_some((capacity / 8).max(1) as u64)
            },
        };
        g.settle_can_finish = program
            .sir
            .updates
            .observe
            .iter()
            .chain(self.incremental.iter().flat_map(|cone| &cone.units))
            .any(|unit| g.unit_finishes(unit));
        let mut guards = if self.cyclic || !self.service_processes.is_empty() {
            ordered_service.map(|service| ordered::Guards::new(&mut g, service))
        } else {
            None
        };
        let waits: Vec<(usize, &Wait)> = self
            .kernels
            .iter()
            .enumerate()
            .filter_map(|(index, kernel)| Some((index, kernel.as_ref()?.wait.as_ref()?)))
            .collect();
        // The kernels that delay, with the status slot of those that also
        // wait, which tells whether they wait for their wake time.
        let delays: Vec<(usize, Option<AbsoluteAddr>)> = self
            .kernels
            .iter()
            .enumerate()
            .filter_map(|(index, kernel)| {
                let kernel = kernel.as_ref().filter(|kernel| kernel.delays)?;
                let status = kernel
                    .wait
                    .is_some()
                    .then_some(schema.processes[index].status);
                Some((index, status))
            })
            .collect();
        // The bit of each kernel in the ready mask: its place among the
        // kernels the scheduler runs, in kernel order.
        let ordinals = ordinals(&self.kernels);
        let checks = waits_of(&self.kernels, &ordinals, schema);
        let status_kernels = |status| {
            self.kernels
                .iter()
                .enumerate()
                .filter(|(index, kernel)| {
                    kernel.is_some()
                        && returns_status(
                            &program.sir.processes[*index],
                            schema.processes[*index].status,
                            status,
                        )
                })
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
        };
        let mut samples = Vec::new();
        if schema.wait_sites.iter().any(|s| s.sampled) {
            let mut next = vec![0; self.kernels.len()];
            for site in &schema.wait_sites {
                if site.sampled && self.kernels[site.process].is_some() {
                    samples.push((site.process, next[site.process]));
                }
                next[site.process] += 1;
            }
        }
        let publishers = if samples.is_empty() {
            Vec::new()
        } else {
            status_kernels(ProcessStatus::PublishOutput)
        };
        let observed = status_kernels(ProcessStatus::AssertionObserved);
        let reactive = status_kernels(ProcessStatus::AssertionReactive);
        let deferred = status_kernels(ProcessStatus::DeferActive);
        let assertions = !observed.is_empty() || !reactive.is_empty();
        let observed_entry = assertions.then(|| g.b.new_block());
        let reactive_entry = assertions.then(|| g.b.new_block());
        let reactive_end = assertions.then(|| g.b.new_block());
        let slot_done = assertions.then(|| g.b.new_block());
        // The caller supplies the dirty flag. Timed runs must start dirty:
        // checkpoint restores and partial-slot exits need a fresh settle.
        // A host clock batch may instead enter with already settled inputs.
        let host_inputs = ordered_service.is_some();
        let header = g.b.new_block();
        let cx = Slot {
            program,
            slots,
            schema,
            edged: &edged,
            tracked: &tracked,
            clock_bits,
            waits: &waits,
            delays: &delays,
            ordinals: &ordinals,
            checks: &checks,
            samples: &samples,
            publishers: &publishers,
            observed: &observed,
            reactive: &reactive,
            deferred: &deferred,
            assertions,
            observed_entry,
            reactive_entry,
            reactive_end,
            slot_done,
            host_inputs,
            header,
        };
        // Each phase names the blocks it makes and those made before it that
        // it fills (`GeneratedUnit::block_roles`): `header` is made here and
        // filled by the next-slot phase, the settle's entry by the settle.
        let mut phase = g.b.next_block_id();
        let mut sealed = g.b.sealed_blocks().len();
        let mut tag = |g: &mut Generator<'_>, role: &str| {
            let end = g.b.next_block_id();
            let role = format!("scheduler: {role}");
            let filled: Vec<usize> = g.b.sealed_blocks()[sealed..]
                .iter()
                .map(|block| block.0)
                .filter(|&block| block < phase)
                .collect();
            // A single block is narrower than the phase that made it, so
            // this role wins over that one.
            g.block_roles.extend(
                filled
                    .into_iter()
                    .map(|block| (block, block + 1, role.clone())),
            );
            g.block_roles.push((phase, end, role));
            phase = end;
            sealed = g.b.sealed_blocks().len();
        };
        tag(&mut g, "setup");
        let (time, started, run, stopped) = self.next_slot(&mut g, &cx, &nbas);
        tag(&mut g, "next slot");

        let internal_exit = g.exit_block(SchedulerExit::Internal);
        let (host_entry, host_levels) =
            self.start_slot(&mut g, &cx, &nbas, &guards, time, run, internal_exit);
        tag(&mut g, "slot start");
        let finish_exit = g.exit_block(SchedulerExit::Finish);
        // A host that watches every update sees each kernel run, the host
        // clocks a slot applies and each settle (IEEE 1800-2023 38.36.1).
        let updates = g.update_service();
        let pick = g.b.new_block();
        let entry_done = pick;
        self.apply_host_clocks(
            &mut g,
            &cx,
            started,
            time,
            host_entry,
            host_levels,
            updates,
            finish_exit,
            entry_done,
        );
        tag(&mut g, "host clocks");

        let (pass_end, runs) = self.pick_kernel(&mut g, &cx, pick, internal_exit);
        tag(&mut g, "kernel pick");
        self.run_kernels(
            &mut g,
            &cx,
            &mut guards,
            runs,
            time,
            pick,
            finish_exit,
            internal_exit,
            updates,
        );
        tag(&mut g, "kernel runs");

        let (slot_end, domains, resume_domains) = self.settle_pass(
            &mut g,
            &cx,
            &mut guards,
            time,
            pass_end,
            host_entry,
            pick,
            internal_exit,
        );

        tag(&mut g, "process phase settle");
        // The domains the edges trigger, then the NBA region.
        g.b.switch_to_block(domains);
        self.observe_slot(&mut g, &tracked, &checks, finish_exit, true);
        if !self.active.is_empty() || self.ordered.is_some() {
            self.batch_active(
                &mut g,
                &tracked,
                slot_end,
                finish_exit,
                &checks,
                pick,
                resume_domains.expect("active resume block"),
            );
        } else if !self.derived.is_empty()
            || !self.counted.is_empty()
            || self.events.iter().any(|event| event.any_settled)
        {
            // Unspecified domains use rising edges for scheduled writes, but
            // any change for later settled waves. Keep that ordering when
            // another clock's commit changes the domain's inputs.
            self.batch(
                &mut g,
                &tracked,
                slot_end,
                finish_exit,
                &checks,
                pick,
                resume_domains,
            );
        } else {
            self.simple_domains(
                &mut g,
                &cx,
                updates,
                slot_end,
                pick,
                finish_exit,
                internal_exit,
            );
        }

        tag(&mut g, "domain waves");
        self.rearm_clocks(&mut g, &cx, slot_end, started, time);
        self.drain_woken(&mut g, &cx, &guards, time, pick, internal_exit);
        self.assertion_regions(&mut g, &cx, pick);
        // The slot's deferred assertion reports mature, and the heap may
        // want the host (`native_slot_end_mode`).
        let heap_mode = super::native_slot_end_mode(&program.runtime);
        let heap_returns = match heap_mode {
            super::NativeSlotEnd::None => None,
            super::NativeSlotEnd::HeapOnly => Some(Self::emit_heap_attention(&mut g)),
            super::NativeSlotEnd::ServiceCall => self.service_function.map(|service| {
                let context = g.load_at(
                    slots.defer_limit_settle,
                    celox_design::SCHEDULER_HOST_CONTEXT_BIT,
                    64,
                );
                let process = g.constant(u64::MAX, 64);
                let request = g.constant(crate::simulator::native_io::SLOT_END, 64);
                let first = g.constant(0, 64);
                let result = g.b.alloc_bit(64, false);
                g.b.emit(SIRInstruction::ExternCall {
                    dst: Some(result),
                    func: service,
                    args: vec![context, process, request, time, first],
                });
                let failed = g.equals(result, 1);
                let next = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: failed,
                    true_block: (internal_exit, Vec::new()),
                    false_block: (next, Vec::new()),
                });
                g.b.switch_to_block(next);
                g.equals(result, 2)
            }),
        };
        // The run returns after the slot that reaches its budget, or in
        // which its runtime events reach a batch, so that the host drains
        // them before the ring buffer overflows.
        let count = g.load(slots.count, SCHEDULER_TIME_WIDTH);
        let budget = g.load(slots.budget, SCHEDULER_TIME_WIDTH);
        let mut returns = g.binary(1, count, BinaryOp::GeU, budget);
        if let Some(heap_returns) = heap_returns {
            returns = g.binary(1, returns, BinaryOp::Or, heap_returns);
        }
        if let Some(batch) = g.event_batch {
            let events = g.load(slots.events, SCHEDULER_TIME_WIDTH);
            let batch = g.constant(batch, SCHEDULER_TIME_WIDTH);
            let full = g.binary(1, events, BinaryOp::GeU, batch);
            returns = g.binary(1, returns, BinaryOp::Or, full);
        }
        // A run that returns there has not judged its next slot.
        let unjudged = g.b.new_block();
        let fast_loop = match self
            .single_delay_clock_fast_loop_config(&g, &cx, &nbas, &guards, updates, heap_mode)
        {
            Ok(cfg) => Some(cfg),
            Err(why) => {
                tracing::debug!(reason = why, "scheduler fast loop skipped");
                None
            }
        };
        let next_iter = if fast_loop.is_some() {
            g.b.new_block()
        } else {
            header
        };
        g.b.seal_block(SIRTerminator::Branch {
            cond: returns,
            true_block: (unjudged, Vec::new()),
            false_block: (next_iter, Vec::new()),
        });
        g.b.switch_to_block(unjudged);
        let unknown = g.constant(celox_design::SCHEDULER_NEXT_UNJUDGED, SCHEDULER_TIME_WIDTH);
        g.store(slots.next, SCHEDULER_TIME_WIDTH, unknown);
        g.b.seal_block(SIRTerminator::Jump(stopped, Vec::new()));
        if let Some(cfg) = fast_loop {
            tag(&mut g, "slot end");
            self.emit_single_delay_clock_fast_loop(
                &mut g,
                &cx,
                cfg,
                next_iter,
                unjudged,
                finish_exit,
            );
            tag(&mut g, "fast loop");
        } else {
            tag(&mut g, "slot end");
        }
        let reuse_eager = self.can_reuse_eager(&g, &cx);
        g.emit_settle(
            &program.sir.updates.observe,
            finish_exit,
            internal_exit,
            updates.map(|service| (service, &checks[..], &self.events[..])),
            reuse_eager,
        );
        tag(&mut g, "settle");
        if let Some(lazy) = &self.lazy {
            g.emit_eager(&lazy.eager, finish_exit, internal_exit, reuse_eager);
        }
        if let Some(guards) = guards {
            guards.emit(&mut g, internal_exit);
        }
        tag(&mut g, "eager settle and guards");
        let sites = g
            .profile
            .take()
            .map(profile::Counters::into_sites)
            .unwrap_or_default();
        let block_roles = std::mem::take(&mut g.block_roles);
        GeneratedUnit {
            unit: g.finish(),
            sites,
            block_roles,
        }
    }
}
