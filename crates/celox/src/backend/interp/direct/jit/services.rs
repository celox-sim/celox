//! Stateful operations used by native direct entries. Native control flow
//! owns branches, continuations and suspension. Only the calling thread can
//! access the heap, signal observers and outstanding sampled writes.
use super::*;
use crate::backend::native::backend::HotspotCode;
use crate::backend::native::backend::NativeSimFunc;
use celox_runtime::backend::NativeProcessCode;

pub(super) type Service =
    Box<dyn Fn(&mut Eval<'_>, &mut Vec<Write>, &mut Scratch) -> Exec<u64> + Send + Sync>;

// A loop can leave through disable as well as through its own test. Key
// temporary values by the static site so either path can re-enter it.
#[derive(Default)]
pub(super) struct Scratch {
    counts: HashMap<usize, usize>,
    cursors: HashMap<usize, loops::ForCursor>,
    progress: HashMap<usize, SIRValue>,
    // Feedback components never nest. Reuse one snapshot for the activation.
    feedback: FeedbackState,
}

#[derive(Default)]
pub(super) struct FlowTargets {
    pub(super) heap_access: bool,
    jumps: Vec<(celox_sir::BlockId, celox_sir::BlockId)>,
    named: Vec<(u64, celox_sir::BlockId)>,
    sampling_call: bool,
    random: Option<(usize, u32)>,
    signed: Option<usize>,
    pub(super) stream: Option<(AbsoluteAddr, u32)>,
}

pub(super) struct Services {
    operations: Vec<Service>,
    slot: AbsoluteAddr,
}

// The first field is the one-element native kernel table. Its address is
// installed in the state header only for a synchronous native activation.
#[repr(C)]
struct Frame<'a> {
    entry: NativeSimFunc,
    slot: SignalSlot,
    services: &'a Services,
    eval: Eval<'a>,
    pending: &'a mut Vec<Write>,
    scratch: Scratch,
    error: Option<SimulatorErrorCode>,
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
unsafe extern "sysv64" fn service(state: *mut u8) -> i64 {
    // SAFETY: called with the private entry table installed by Services::run.
    unsafe { service_impl(state) }
}
#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
unsafe extern "C" fn service(state: *mut u8) -> i64 {
    // SAFETY: called with the private entry table installed by Services::run.
    unsafe { service_impl(state) }
}

unsafe fn service_impl(state: *mut u8) -> i64 {
    // SAFETY: the state and private frame remain live across this call.
    // No reference to the frame or slice of the state is held by the caller.
    let frame = unsafe {
        &mut *state
            .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
            .cast::<*mut Frame<'_>>()
            .read_unaligned()
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let index = frame.eval.backend.get_as::<u64>(frame.slot);
        let op = frame
            .services
            .operations
            .get(index as usize)
            .ok_or(SimulatorErrorCode::InternalError)?;
        let value = op(&mut frame.eval, frame.pending, &mut frame.scratch)?;
        frame.eval.backend.set(frame.slot, value);
        Ok(())
    }))
    .unwrap_or(Err(SimulatorErrorCode::InternalError));
    match result {
        Ok(()) => 0,
        Err(error) => {
            frame.error = Some(error);
            -1
        }
    }
}

impl Services {
    pub(super) fn new(operations: Vec<Service>, slot: AbsoluteAddr) -> Self {
        Self { operations, slot }
    }

    pub(super) fn run(
        &self,
        key: EntryKey,
        code: &HotspotCode,
        program: &mut Program,
        backend: &mut InterpBackend,
    ) -> Exec {
        let state = backend.memory.as_mut_ptr().cast::<u8>();
        let size = backend.memory.len_words() * 8;
        let mut writes = Vec::new();
        let kernel = match key {
            EntryKey::Process(id) => program.kernels.get(id),
            _ => None,
        };
        let pending = match key {
            EntryKey::EvalOnly(id) => &mut program.domains[id].pending,
            _ => &mut writes,
        };
        let mut frame = Frame {
            entry: service,
            slot: backend.resolve_signal(&self.slot),
            services: self,
            eval: Eval {
                index_values: Vec::new(),
                fixed_source: None,
                depth: 0,
                references: Vec::new(),
                backend,
                signals: &program.signals,
                functions: &program.functions,
                sites: &program.sites,
                observer: &program.observer,
                time: program.time,
                working: None,
                random: kernel.and_then(|k| k.random),
                signed_random: kernel.and_then(|k| k.signed_random),
            },
            pending,
            scratch: Scratch::default(),
            error: None,
        };
        // No slice of the image may live across a callback. The table is
        // private to this invocation and no pointer is saved in a checkpoint.

        // SAFETY: the native entry and header belong to this backend. All
        // accesses to the allocation are synchronous on the simulation thread.
        let result = unsafe {
            let header = state
                .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                .cast::<u64>();
            let saved = header.read_unaligned();
            header
                .cast::<*mut Frame<'_>>()
                .write_unaligned(std::ptr::from_mut(&mut frame));
            let result = code.invoke(0, state, size);
            header.write_unaligned(saved);
            result
        };

        if let Some(error) = frame.error {
            return Err(error);
        }
        result?;
        if matches!(key, EntryKey::EvalApply(_)) {
            for write in frame.pending.drain(..) {
                frame.eval.apply(write);
            }
        }
        Ok(())
    }
}

impl Compiler<'_> {
    // Services return a Boolean or zero. A failed service must leave the
    // generated entry immediately, before any later HDL side effects.
    pub(super) fn service(
        &mut self,
        op: impl Fn(&mut Eval<'_>, &mut Vec<Write>) -> Exec<u64> + Send + Sync + 'static,
    ) -> RegisterId {
        self.local(move |e, w, _| op(e, w))
    }

    fn local(
        &mut self,
        op: impl Fn(&mut Eval<'_>, &mut Vec<Write>, &mut Scratch) -> Exec<u64> + Send + Sync + 'static,
    ) -> RegisterId {
        let ops = self.services.as_mut().expect("runtime entry");
        let id = ops.len();
        let random = self.flow.random;
        let signed = self.flow.signed;
        ops.push(Box::new(move |e, w, scratch| {
            let saved = (e.random, e.signed_random);
            if let Some((index, seed)) = random {
                e.random = Some((e.signals[index], seed));
            }
            if let Some(index) = signed {
                e.signed_random = Some(e.signals[index]);
            }
            let result = op(e, w, scratch);
            (e.random, e.signed_random) = saved;
            result
        }));
        // The native kernel ABI makes every state write visible to the
        // callback, invalidates cached reads, and propagates an error status.
        let slot = self.source.service_slot;
        self.put(slot, id as u64).expect("private service slot");
        self.b.emit(I::ExternCall {
            func: celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG,
            args: vec![],
            dst: None,
        });
        self.load(slot).expect("private service slot")
    }

    // A service in one branch should not force unrelated arithmetic through
    // the runtime. Probe only the expression in a fresh builder: inlining a
    // function can emit stores and branches before discovering a host call.
    // During a sampled call, reads must see its private working values.
    fn can_emit(&self, expr: &Expr, dst: Option<AbsoluteAddr>) -> bool {
        let used = self.b.built().instructions;
        if self.flow.sampling_call || used >= super::MAX_EXPR_INSTRUCTIONS {
            return false;
        }
        let mut probe = self.probe();
        let Some(value) = probe.expr(expr) else {
            return false;
        };
        dst.is_none_or(|a| probe.store(a, value).is_some())
            && used + probe.b.built().instructions <= super::MAX_EXPR_INSTRUCTIONS
    }

    fn probe(&self) -> Compiler<'_> {
        Compiler {
            keep_unknown: self.keep_unknown,
            schema: self.schema,
            functions: self.functions,
            active: Vec::new(),
            services: None,
            flow: Default::default(),
            source: self.source,
            layout: self.layout,
            observer: self.observer,
            b: SIRBuilder::new(),
        }
    }

    pub(super) fn test(&mut self, expr: &Expr) -> Option<RegisterId> {
        if self.services.is_none() || self.can_emit(expr, None) {
            let value = self.expr(expr)?;
            return Some(self.branch_bits(value));
        }
        let expr = expr.clone();
        Some(self.service(move |e, _| e.test(&expr).map(u64::from)))
    }

    pub(super) fn sample_signal(&mut self, i: usize, expr: &Expr) -> Option<()> {
        let dst = self.source.addresses[i];
        if self.services.is_none() || self.can_emit(expr, Some(dst)) {
            let value = self.expr(expr)?;
            return self.store(dst, value);
        }
        let expr = expr.clone();
        self.service(move |e, _| {
            let value = e.expr(&expr)?;
            e.store_signal(e.signals[i], value);
            Ok(0)
        });
        Some(())
    }

    pub(super) fn runtime_statement(&mut self, s: &Stmt, sampling: bool) {
        match s {
            Stmt::If(expr, yes, no) => {
                let cond = self.test(expr).unwrap();
                let left = self.b.new_block();
                let right = self.b.new_block();
                let end = self.b.new_block();
                self.b.seal_block(Term::Branch {
                    cond,
                    true_block: (left, vec![]),
                    false_block: (right, vec![]),
                });
                for (block, body) in [(left, yes), (right, no)] {
                    self.b.switch_to_block(block);
                    for s in body {
                        self.runtime_statement(s, sampling);
                    }
                    self.b.seal_block(Term::Jump(end, vec![]));
                }
                self.b.switch_to_block(end);
            }
            Stmt::Block(body) | Stmt::OnChange(_, body, _) => {
                for s in body {
                    self.runtime_statement(s, sampling);
                }
            }
            Stmt::CopyOut(store) => {
                if sampling {
                    let store = store.clone();
                    self.service(move |e, w| {
                        e.sample_parts(std::slice::from_ref(store.as_ref()), w)?;
                        Ok(0)
                    });
                } else {
                    self.runtime_statement(store, false);
                }
            }
            Stmt::Active(s) | Stmt::Blocking(s) => self.runtime_statement(s, false),
            // Probe the whole assignment. Copying unpacked elements and
            // wide buses does not require loading the RHS into one register.
            Stmt::Assign(..)
            | Stmt::Store(..)
            | Stmt::Parallel(_)
            | Stmt::Loop { .. }
            | Stmt::Emit(..)
                if !sampling && !self.flow.sampling_call && {
                    let mut probe = self.probe();
                    probe.statement(s).is_some()
                        && self.b.built().instructions + probe.b.built().instructions
                            <= super::MAX_EXPR_INSTRUCTIONS
                } =>
            {
                self.statement(s).expect("probed native statement")
            }
            Stmt::Assign(i, expr) if !sampling && matches!(expr.op, Op::ReadMemory(..)) => {
                let (i, expr) = (*i, expr.clone());
                self.service(move |e, _| {
                    e.assign_memory(i, &expr)?;
                    Ok(0)
                });
            }
            Stmt::Store(..) | Stmt::Assign(..) => {
                let stmt = s.clone();
                self.service(move |e, writes| {
                    if let Some(write) = e.sample(&stmt)? {
                        e.issue(write, sampling.then_some(writes));
                    }
                    Ok(0)
                });
            }
            Stmt::Eval(expr) => {
                let expr = expr.clone();
                self.service(move |e, _| e.expr(&expr).map(|_| 0));
            }
            Stmt::Emit(site, args) => {
                let (site, args) = (*site, args.clone());
                self.service(move |e, _| e.emit(site, &args).map(|_| 0));
            }
            Stmt::Parallel(body) => {
                let parts = body.clone();
                self.service(move |e, w| {
                    let mut values = Vec::with_capacity(parts.len());
                    e.sample_parts(&parts, &mut values)?;
                    for v in values {
                        e.issue(v, sampling.then_some(&mut *w));
                    }
                    Ok(0)
                });
            }
            Stmt::RandomStream { state, seed, body } => {
                let saved = (self.flow.random, self.flow.signed);
                if let Some(seed) = seed {
                    self.flow.random = Some((*state, *seed));
                } else {
                    self.flow.signed = Some(*state);
                }
                self.body(body, sampling);
                (self.flow.random, self.flow.signed) = saved;
            }
            Stmt::Call(body) => {
                let outer = sampling && !self.flow.sampling_call;
                if outer {
                    self.flow.sampling_call = true;
                    self.service(|e, _| {
                        e.working = Some(HashMap::default());
                        Ok(0)
                    });
                }
                self.body(body, sampling);
                if outer {
                    self.flow.sampling_call = false;
                    self.service(|e, _| {
                        e.working = None;
                        Ok(0)
                    });
                }
            }
            Stmt::Named(id, _, body) => {
                let end = self.b.new_block();
                self.flow.named.push((*id, end));
                self.body(body, sampling);
                self.flow.named.pop();
                self.jump(end);
                self.b.switch_to_block(end);
            }
            Stmt::Disable(_) | Stmt::Break | Stmt::Continue => {
                let target = match s {
                    Stmt::Disable(id) => self
                        .flow
                        .named
                        .iter()
                        .rev()
                        .find_map(|(i, end)| (id == i).then_some(*end)),
                    Stmt::Break => self.flow.jumps.last().map(|j| j.0),
                    _ => self.flow.jumps.last().map(|j| j.1),
                };
                if let Some(target) = target {
                    self.jump(target);
                    let dead = self.b.new_block();
                    self.b.switch_to_block(dead);
                }
            }
            Stmt::Loop { .. } | Stmt::For(_) => self.runtime_loop(s, sampling),
        }
    }

    fn jump(&mut self, target: celox_sir::BlockId) {
        self.b.seal_block(Term::Jump(target, vec![]));
    }
    fn body(&mut self, body: &[Stmt], sampling: bool) {
        for stmt in body {
            self.runtime_statement(stmt, sampling)
        }
    }
    fn runtime_loop(&mut self, s: &Stmt, sampling: bool) {
        use celox_frontend_core::direct::LoopTest;
        let site = self.services.as_ref().unwrap().len();
        let head = self.b.new_block();
        let enter = self.b.new_block();
        let advance = self.b.new_block();
        let exit = self.b.new_block();
        let (body, step, progress, test) = match s {
            Stmt::Loop {
                test,
                body,
                step,
                progress,
            } => {
                if let LoopTest::Repeat(e) = test.as_ref() {
                    let count = e.clone();
                    self.local(move |e, _, scratch| {
                        let bits = e.expr(&count)?;
                        let n = if !bits.mask.is_zero()
                            || count.signed && bits.payload.bit(count.width as u64 - 1)
                        {
                            0
                        } else {
                            bits.payload.to_usize().unwrap_or(usize::MAX)
                        };
                        scratch.counts.insert(site, n);
                        Ok(0)
                    });
                }
                (&body[..], &step[..], *progress, Some(test.as_ref()))
            }
            Stmt::For(f) => {
                let (lo, hi, reverse, inclusive) = (
                    f.start.clone(),
                    f.end.clone(),
                    f.op == BinaryOp::Sub,
                    f.inclusive,
                );
                self.local(move |e, _, scratch| {
                    scratch
                        .cursors
                        .insert(site, e.for_cursor(&lo, &hi, reverse, inclusive)?);
                    Ok(0)
                });
                (&f.body[..], &[][..], None, None)
            }
            _ => unreachable!(),
        };
        self.jump(head);
        self.b.switch_to_block(head);
        let condition = match test {
            Some(LoopTest::Before(expr)) => self.test(expr),
            Some(LoopTest::Repeat(_)) => Some(self.local(move |_, _, scratch| {
                let n = scratch.counts.get_mut(&site).unwrap();
                if *n == 0 {
                    return Ok(0);
                }
                *n -= 1;
                Ok(1)
            })),
            None => {
                let Stmt::For(f) = s else { unreachable!() };
                let (reverse, inclusive, counter) = (f.op == BinaryOp::Sub, f.inclusive, f.counter);
                Some(self.local(move |e, _, scratch| {
                    if let Some(i) = scratch.cursors[&site].current(reverse, inclusive) {
                        e.store(counter, SIRValue::new(i as u32));
                        Ok(1)
                    } else {
                        Ok(0)
                    }
                }))
            }
            _ => None,
        };
        if let Some(cond) = condition {
            self.b.seal_block(Term::Branch {
                cond,
                true_block: (enter, vec![]),
                false_block: (exit, vec![]),
            });
        } else {
            self.jump(enter);
        }
        self.b.switch_to_block(enter);
        self.flow.jumps.push((exit, advance));
        self.body(body, sampling);
        self.jump(advance);
        self.b.switch_to_block(advance);
        if let Some((index, _)) = progress {
            self.local(move |e, _, scratch| {
                scratch.progress.insert(site, e.read(index));
                Ok(0)
            });
        }
        self.body(step, sampling);
        self.flow.jumps.pop();
        if let Some((index, report)) = progress {
            self.local(move |e, _, scratch| {
                if scratch.progress[&site] == e.read(index) {
                    e.emit(report, &[])?;
                }
                Ok(0)
            });
        }
        if let Stmt::For(f) = s {
            let (op, amount) = (f.op, f.step);
            let name = f.variable_name.clone();
            let clocked = f.clocked;
            self.local(move |_, _, scratch| {
                scratch
                    .cursors
                    .get_mut(&site)
                    .unwrap()
                    .advance(op, amount, &name, clocked)?;
                Ok(0)
            });
        }
        if let Some(LoopTest::After(expr)) = test {
            let cond = self.test(expr).unwrap();
            self.b.seal_block(Term::Branch {
                cond,
                true_block: (head, vec![]),
                false_block: (exit, vec![]),
            });
        } else {
            self.jump(head);
        }
        self.b.switch_to_block(exit);
    }

    fn runtime_driver(&mut self, i: usize, s: &Stmt) {
        if self.observer.sensitive(i) {
            let cond = self.service(move |e, _| Ok(u64::from(e.observer.changed(e.backend, i))));
            let update = self.b.new_block();
            let next = self.b.new_block();
            self.b.seal_block(Term::Branch {
                cond,
                true_block: (update, vec![]),
                false_block: (next, vec![]),
            });
            self.b.switch_to_block(update);
            self.runtime_statement(s, false);
            if s.disarms_during_execution() {
                self.service(move |e, _| {
                    e.observer.changed(e.backend, i);
                    Ok(0)
                });
            }
            self.b.seal_block(Term::Jump(next, vec![]));
            self.b.switch_to_block(next);
        } else {
            self.runtime_statement(s, false);
        }
    }

    // The loop and each driver belong to the compiled pass. The two
    // services share one snapshot, including bus widths that cannot be
    // held in native registers. Sensitive drivers still rearm in order.
    fn runtime_feedback(&mut self, group: &celox_frontend_core::direct::Feedback, body: &[Stmt]) {
        let signals: Arc<[usize]> = group.signals.clone().into();
        let saved = signals.clone();
        self.local(move |e, _, scratch| {
            scratch.feedback.start(e, &saved);
            Ok(0)
        });
        let head = self.b.new_block();
        let done = self.b.new_block();
        self.jump(head);
        self.b.switch_to_block(head);
        for i in group.range.clone() {
            self.runtime_driver(i, &body[i]);
        }
        let changed =
            self.local(move |e, _, scratch| scratch.feedback.repeat(e, &signals).map(u64::from));
        self.b.seal_block(Term::Branch {
            cond: changed,
            true_block: (head, vec![]),
            false_block: (done, vec![]),
        });
        self.b.switch_to_block(done);
    }

    pub(super) fn runtime_comb(&mut self, job: &Job) -> Vec<Unit> {
        let body = &job.comb;
        let mut units = Vec::new();
        let mut groups = job.feedback.iter().peekable();
        let mut skip = 0;
        for (i, s) in body.iter().enumerate() {
            if i < skip {
                continue;
            }
            // A statement boundary has no live registers. Keep the service
            // indices shared but restart the expression budget for each batch.
            if self.b.built().instructions >= super::MAX_EXPR_INSTRUCTIONS / 2 {
                units.extend(self.finish_unit());
                self.b = SIRBuilder::new();
            }
            if let Some(group) = groups.next_if(|g| g.range.start == i) {
                skip = group.range.end;
                if let Some(unit) = job.feedback_unit(self.layout, group) {
                    self.b.inline_execution_unit(&unit);
                    continue;
                }
                self.runtime_feedback(group, body);
                continue;
            }
            if let Some(gate) = job.source.gates.get(&i)
                && let Some(unit) = job.compiler(self.layout).gated(s, gate)
            {
                self.b.inline_execution_unit(&unit);
                continue;
            }
            self.runtime_driver(i, s);
        }
        units.extend(self.finish_unit());
        units
    }
}

#[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_feedback_runs_checked_drivers_in_the_convergence_loop() {
    // One bus is wider than a native register. The small feedback driver
    // and the convergence loop must still be part of the compiled pass.
    let source = "module Top(input bit invert, input logic d, input bit [12:0] index,
        output wire [4096:0] wide, output wire q);
        bit started;
        initial begin @(posedge invert); started = 1; end
        assign wide = {q,4096'b0};
        assign q = invert ? ~wide[index] : d;
    endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("linked_feedback.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let d = sim.signal("d");
    let q = sim.signal("q");
    let invert = sim.signal("invert");
    let wide = sim.signal("wide");
    sim.simulator.set(invert, 0u8);
    // A dynamic select keeps both drivers in the feedback component.
    let index = sim.signal("index");
    sim.simulator.set(index, 4096u16);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in [0u8, 1].into_iter().cycle() {
        sim.simulator.set(d, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let interp = sim.simulator.backend.interp_for_test();
    let groups = &interp.direct.as_ref().unwrap().feedback;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].range.len(), 2);
    let Some(Compilation::Ready(units)) = interp.direct_units.as_deref() else {
        panic!("missing direct units")
    };
    // A snapshot and a convergence check surround the individual drivers.
    assert!(
        units.services[&EntryKey::Comb].operations.len() >= 2,
        "whole component used one interpreter callback"
    );
    for (bits, mask) in [(0u8, 0u8), (0, 1), (1, 1), (1, 0)] {
        sim.simulator.set_four_state(d, bits.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(q), (bits.into(), mask.into()));
        assert_eq!(
            sim.get_four_state(wide),
            (
                BigUint::from(bits) << 4096usize,
                BigUint::from(mask) << 4096usize
            )
        );
    }
    sim.simulator.set(invert, 1u8);
    assert_eq!(
        sim.simulator.eval_comb(),
        Err(SimulatorErrorCode::DetectedTrueLoopCode(1))
    );
}
