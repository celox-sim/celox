//! Veryl TB continuations and clock progress in the shared SIR backend.
mod process;

use super::*;
use celox_sir::BlockId;
use celox_testbench::*;

type Meta = TestbenchScheduler<AbsoluteAddr>;

/// `deferred` when the shared scheduler defers settles: the TB then
/// observes what it reads itself and leaves a deferred settle pending.
pub(super) fn attach(program: &mut LaidOutProgram, deferred: bool) {
    let Some(tb) = program.runtime.testbench.clone() else {
        return;
    };
    let Some(mut meta) = tb.scheduler().cloned() else {
        return;
    };
    let Some(schema) = program.runtime.runtime_schema.scheduler.clone() else {
        return;
    };
    let mut unit = generate(program, &tb, &meta, &schema.slots, deferred);
    bind_recording_callees(&mut unit, &mut program.scheduler_callees, &meta);
    meta.entry = Some(program.sir.processes.len());
    program.sir.processes.push(unit);
    program
        .runtime
        .testbench
        .as_mut()
        .unwrap()
        .set_scheduler(meta);
}

/// The parts of the settle that compute what TB reads load.
struct Cones<'a> {
    observed: bool,
    slicer: CombSlicer<'a>,
    size: usize,
    /// What keeps state from one settle to the next: a settle the TB
    /// requests is an activation of its own.
    stateful: Vec<AbsoluteAddr>,
    known: HashMap<Vec<AbsoluteAddr>, Option<Vec<Unit>>>,
}

impl Cones<'_> {
    /// `None` when the reads need (nearly) the whole settle, or none are
    /// named: the settle itself runs then.
    fn cone(&mut self, reads: &[AbsoluteAddr]) -> Option<Vec<Unit>> {
        if self.observed || reads.is_empty() {
            return None;
        }
        let (slicer, size, stateful) = (&self.slicer, self.size, &self.stateful);
        self.known
            .entry(reads.to_vec())
            .or_insert_with(|| {
                let cone = slicer.slice(reads.iter().chain(stateful).copied());
                let cone_size: usize = cone.iter().map(|unit| instructions(unit).count()).sum();
                (cone_size * 2 < size).then_some(cone)
            })
            .clone()
    }
}

/// Generate the testbench unit again in place, after the shared scheduler's
/// unit it inlines changed.
pub(super) fn regenerate(program: &mut LaidOutProgram, deferred: bool) {
    let Some(tb) = program.runtime.testbench.clone() else {
        return;
    };
    let Some(meta) = tb.scheduler() else {
        return;
    };
    let (Some(entry), Some(schema)) =
        (meta.entry, program.runtime.runtime_schema.scheduler.clone())
    else {
        return;
    };
    let mut unit = generate(program, &tb, meta, &schema.slots, deferred);
    bind_recording_callees(&mut unit, &mut program.scheduler_callees, meta);
    program.sir.processes[entry] = unit;
}

fn put(g: &mut Generator<'_>, a: AbsoluteAddr, value: u64) {
    let value = g.constant(value, 64);
    g.store(a, 64, value);
}
fn jump(g: &mut Generator<'_>, to: BlockId) {
    g.b.seal_block(SIRTerminator::Jump(to, vec![]));
}
fn branch(g: &mut Generator<'_>, cond: RegisterId, yes: BlockId, no: BlockId) {
    g.b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (yes, vec![]),
        false_block: (no, vec![]),
    });
}
fn dispatch(
    g: &mut Generator<'_>,
    selector: RegisterId,
    cases: Vec<SIRSwitchCase>,
    default: BlockId,
) {
    for case in cases {
        let constant = case.value.to_u64_digits().first().copied().unwrap_or(0);
        let matched = g.equals(selector, constant);
        let next = g.b.new_block();
        branch(g, matched, case.target, next);
        g.b.switch_to_block(next);
    }
    jump(g, default);
}
/// `control[TB_PHASE]` after a published time step: the run resumes
/// after its edges.
const PUBLISHED: u64 = u64::MAX - 1;
// Keep the TB's continuation separate from the shared timed scheduler's
// continuation: the TB may resume after running that scheduler.
fn settle_then(g: &mut Generator<'_>, m: &Meta, target: BlockId) {
    let index = match g.continuations.iter().position(|&block| block == target) {
        Some(i) => i,
        None => {
            g.continuations.push(target);
            g.continuations.len() - 1
        }
    };
    put(g, m.control[TB_SETTLE_CONT], index as u64);
    jump(g, g.comb);
}
fn emit_settle(g: &mut Generator<'_>, m: &Meta, units: &[Unit], finish: BlockId, invalid: BlockId) {
    g.b.switch_to_block(g.comb);
    let dirty = g.load(g.slots.dirty, 8);
    let clean = g.equals(dirty, 0);
    let evaluate = g.b.new_block();
    let settled = g.b.new_block();
    branch(g, clean, settled, evaluate);
    g.b.switch_to_block(evaluate);
    let _ = g.observers_before(invalid);
    for unit in units {
        g.inline(unit, finish);
    }
    g.observers_after(invalid);
    let zero = g.constant(0, 8);
    g.store(g.slots.dirty, 8, zero);
    jump(g, settled);
    g.b.switch_to_block(settled);
    let continuation = g.load(m.control[TB_SETTLE_CONT], 64);
    let cases = g
        .continuations
        .iter()
        .enumerate()
        .map(|(i, &target)| SIRSwitchCase {
            value: (i as u64).into(),
            target,
        })
        .collect();
    dispatch(g, continuation, cases, invalid);
}
fn choose(g: &mut Generator<'_>, cond: RegisterId, yes: RegisterId, no: RegisterId) -> RegisterId {
    let r = g.b.alloc_bit(64, false);
    g.b.emit(SIRInstruction::Mux(r, cond, yes, no));
    r
}
/// Whether some process waits on clock `c`: the generator's enable.
fn waited_on(g: &mut Generator<'_>, c: &[AbsoluteAddr; 4]) -> RegisterId {
    let waiters = g.load(c[3], 64);
    let idle = g.equals(waiters, 0);
    g.equals(idle, 0)
}

/// A process starts waiting on `clock`. The generator finishes a whole
/// period before it looks at its enable again, so the next rise is at the
/// later of now and the previous rise plus the period.
fn wait_on_clock(g: &mut Generator<'_>, m: &Meta, clock: usize) {
    let c = m.clocks[clock];
    let now = g.load(m.control[TB_NOW], 64);
    let next = g.load(c[0], 64);
    let late = g.binary(1, next, BinaryOp::LtU, now);
    let next = choose(g, late, now, next);
    g.store(c[0], 64, next);
    let waiters = g.load(c[3], 64);
    let one = g.constant(1, 64);
    let waiters = g.binary(64, waiters, BinaryOp::Add, one);
    g.store(c[3], 64, waiters);
}

fn equals_slot(g: &mut Generator<'_>, a: AbsoluteAddr, value: u64) -> RegisterId {
    let r = g.load(a, 64);
    g.equals(r, value)
}
fn copy(g: &mut Generator<'_>, program: &LaidOutProgram, from: AbsoluteAddr, to: AbsoluteAddr) {
    let info = &program.design.state_objects[&from];
    let elements = info.array_dims.iter().product::<usize>().max(1);
    let width = info.width / elements;
    for index in 0..elements {
        let r = if info.is_4state {
            g.b.alloc_logic(width)
        } else {
            g.b.alloc_bit(width, false)
        };
        g.b.emit(SIRInstruction::Load(
            r,
            stable(from),
            SIROffset::Static(index * width),
            width,
        ));
        g.b.emit(SIRInstruction::Store(
            stable(to),
            SIROffset::Static(index * width),
            width,
            r,
            vec![],
            vec![],
        ));
    }
}
fn sites<'a>(
    body: &'a [SemanticStatement<AbsoluteAddr>],
    out: &mut Vec<&'a SemanticStatement<AbsoluteAddr>>,
) {
    for s in body {
        out.push(s);
        match s {
            SemanticStatement::If {
                then_block,
                else_block,
                ..
            } => {
                sites(then_block, out);
                sites(else_block, out);
            }
            SemanticStatement::For { body, .. } => sites(body, out),
            _ => {}
        }
    }
}

type Expr = ExprBytecode<StateLocation<AbsoluteAddr>>;

/// Run the compiled kernel of `expr` and load its value.
fn evaluate(
    g: &mut Generator<'_>,
    program: &LaidOutProgram,
    slots: &SchedulerSlots<AbsoluteAddr>,
    expr: &Expr,
) -> RegisterId {
    let expr = expr.kernel().expect("lowered testbench expression");
    g.b.inline_execution_unit(&program.sir.processes[expr.entry]);
    if !expr.writes.is_empty() {
        let dirty = g.constant(1, 8);
        g.store(slots.dirty, 8, dirty);
    }
    if !expr.four_state {
        return g.load_at(expr.result.address, expr.result.byte_offset * 8, expr.width);
    }
    // A result with unknown bits keeps them in a logic register.
    let result = g.b.alloc_logic(expr.width);
    g.b.emit(SIRInstruction::Load(
        result,
        stable(expr.result.address),
        SIROffset::Static(expr.result.byte_offset * 8),
        expr.width,
    ));
    result
}

fn is_logic(g: &Generator<'_>, value: RegisterId) -> bool {
    matches!(g.b.register(&value), celox_sir::RegisterType::Logic { .. })
}

/// Whether `value` is true as a condition: it has a known one bit, whatever
/// its unknown bits (IEEE 1800-2023 12.4, 16.3).
fn truth(g: &mut Generator<'_>, value: RegisterId) -> RegisterId {
    if !is_logic(g, value) {
        let width = g.b.register(&value).width();
        let zero = g.constant(0, width);
        return g.binary(1, value, BinaryOp::Ne, zero);
    }
    let any = g.b.alloc_logic(1);
    g.b.emit(SIRInstruction::Unary(any, celox_design::UnaryOp::Or, value));
    two_state(g, any)
}

/// `value` with its unknown bits read as 0 (IEEE 1800-2023 6.11.2).
fn two_state(g: &mut Generator<'_>, value: RegisterId) -> RegisterId {
    if !is_logic(g, value) {
        return value;
    }
    let result = g.b.alloc_bit(g.b.register(&value).width(), false);
    g.b.emit(SIRInstruction::Unary(
        result,
        celox_design::UnaryOp::ToTwoState,
        value,
    ));
    result
}

/// `value` at `width` bits: truncated, or extended with zeros as the host
/// writes an event argument. Unknown bits stay unknown.
fn resize(g: &mut Generator<'_>, value: RegisterId, width: usize) -> RegisterId {
    let source = g.b.register(&value).width();
    let result = if is_logic(g, value) {
        g.b.alloc_logic(width)
    } else {
        g.b.alloc_bit(width, false)
    };
    if width < source {
        g.b.emit(SIRInstruction::Slice(result, value, 0, width));
    } else {
        g.b.emit(SIRInstruction::Unary(
            result,
            celox_design::UnaryOp::Ident,
            value,
        ));
    }
    result
}

/// The DUT storage `expr` loads.
fn dut_reads(program: &LaidOutProgram, expr: &Expr) -> Vec<AbsoluteAddr> {
    let mut reads: Vec<_> = expr
        .ops()
        .iter()
        .filter_map(|op| match op {
            ExprOpcode::LoadU64 { location, .. }
            | ExprOpcode::LoadWide { location, .. }
            | ExprOpcode::LoadIndexed { location, .. }
            | ExprOpcode::LoadArraySlice { location, .. }
            | ExprOpcode::LoadBitSelect { location, .. }
            | ExprOpcode::LoadString { location, .. } => program
                .runtime
                .rtl_accesses
                .contains(&location.address)
                .then_some(location.address),
            _ => None,
        })
        .collect();
    reads.sort_unstable();
    reads.dedup();
    reads
}

/// The arguments of a message, or `None` when one is a string: compiled
/// code holds those as heap handles, which the host formats.
fn message_args(
    message: &Option<AssertMessage<SemanticArgument<AbsoluteAddr>>>,
) -> Option<&[SemanticArgument<AbsoluteAddr>]> {
    let args = match message {
        None => &[][..],
        Some(AssertMessage::Formatted { args, .. } | AssertMessage::DynamicArgs(args)) => args,
    };
    (!args.iter().any(|arg| arg.is_string)).then_some(args)
}

/// The simulation time the host formats the reports of a run with when it
/// ends here.
fn report_time(g: &mut Generator<'_>, m: &Meta) -> RegisterId {
    if m.processes.len() == 1 && m.clocks.len() <= 1 && m.generators.is_empty() {
        g.load(m.control[TB_TICKS], 64)
    } else {
        g.load(m.control[TB_REPORT_TIME], 64)
    }
}

/// Give the runtime events recorded since the last marker the current
/// report time.
fn mark(g: &mut Generator<'_>, m: &Meta) {
    let Some(site_id) = m.marker_site else {
        return;
    };
    let time = report_time(g, m);
    g.b.emit(SIRInstruction::RuntimeEvent {
        site_id,
        args: vec![time],
    });
    put(g, m.control[TB_UNMARKED], 0);
    let pending = g.load(m.control[TB_PENDING], 64);
    let one = g.constant(1, 64);
    let pending = g.binary(64, pending, BinaryOp::Add, one);
    g.store(m.control[TB_PENDING], 64, pending);
}

/// Whether the host should drain the runtime events before the ring
/// buffer can overflow. The events of a time step or statement are recorded
/// before the next check: leave room for nearly a whole buffer of them, as
/// when every time step's events were drained.
fn drain_due(g: &mut Generator<'_>, m: &Meta, capacity: usize) -> RegisterId {
    let pending = g.load(m.control[TB_PENDING], 64);
    let limit = g.constant((capacity / 8).max(1) as u64, 64);
    g.binary(1, pending, BinaryOp::GeU, limit)
}

/// Settle what a statement observes before it runs, as the host does:
/// everything for a message, otherwise what `expr` reads.
fn settle_for(
    g: &mut Generator<'_>,
    m: &Meta,
    cones: &mut Cones<'_>,
    deferred: bool,
    reads: Vec<AbsoluteAddr>,
    everything: bool,
    finish: BlockId,
) {
    if !everything && reads.is_empty() {
        return;
    }
    let after = g.b.new_block();
    match (deferred && !everything)
        .then(|| cones.cone(&reads))
        .flatten()
    {
        Some(units) => {
            let dirty = g.load(g.slots.dirty, 8);
            let clean = g.equals(dirty, 0);
            let compute = g.b.new_block();
            branch(g, clean, after, compute);
            g.b.switch_to_block(compute);
            for unit in &units {
                g.inline(unit, finish);
            }
            jump(g, after);
        }
        None => settle_then(g, m, after),
    }
    g.b.switch_to_block(after);
}

/// Yield to the host to run statement of process `i` there.
fn host_statement(g: &mut Generator<'_>, m: &Meta, i: usize) {
    put(g, m.control[TB_PHASE], 2 + 2 * i as u64);
    put(g, m.control[TB_EXIT], TB_HOST);
    g.b.seal_block(SIRTerminator::Return);
}

/// Resume process `i` after a statement that recorded runtime events,
/// draining them in the host first when the buffer fills.
fn resume_after_events(g: &mut Generator<'_>, m: &Meta, i: usize, run: BlockId, capacity: usize) {
    mark(g, m);
    let due = drain_due(g, m, capacity);
    let drain = g.b.new_block();
    branch(g, due, drain, run);
    g.b.switch_to_block(drain);
    put(g, m.control[TB_PHASE], 2 + 2 * i as u64);
    put(g, m.control[TB_EXIT], TB_DRAIN);
    g.b.seal_block(SIRTerminator::Return);
}

/// Account for the edges of the time step in `control[TB_NOW]`: count
/// the tick, schedule each fired clock's next edges and count down the
/// processes waiting on it.
fn account_edges(g: &mut Generator<'_>, m: &Meta, overflow: BlockId) {
    let now = g.load(m.control[TB_NOW], 64);
    let ticks = g.load(m.control[TB_TICKS], 64);
    let limit = g.load(m.control[TB_LIMIT], 64);
    let active = g.binary(1, ticks, BinaryOp::LtU, limit);
    let running = equals_slot(g, m.control[TB_STOPPED], 0);
    let active = g.binary(1, active, BinaryOp::And, running);
    let mut rising = g.constant(0, 1);
    for (clock, c) in m.clocks.iter().enumerate() {
        let enabled = waited_on(g, c);
        let next = g.load(c[0], 64);
        let due = g.binary(1, next, BinaryOp::Eq, now);
        let due = g.binary(1, due, BinaryOp::And, enabled);
        let due = g.binary(1, due, BinaryOp::And, active);
        rising = g.binary(1, rising, BinaryOp::Or, due);
        let fall = g.load(c[1], 64);
        let falling = g.binary(1, fall, BinaryOp::Eq, now);
        let armed = g.load(c[2], 64);
        let not_due = g.equals(falling, 0);
        let zero = g.constant(0, 64);
        let remain = choose(g, not_due, armed, zero);
        g.store(c[2], 64, remain);
        let fire = g.b.new_block();
        let skip = g.b.new_block();
        branch(g, due, fire, skip);
        g.b.switch_to_block(fire);
        let period = g.constant(m.periods[clock], 64);
        let next = g.binary(64, now, BinaryOp::Add, period);
        let wraps = g.binary(1, next, BinaryOp::LtU, now);
        let valid = g.b.new_block();
        branch(g, wraps, overflow, valid);
        g.b.switch_to_block(valid);
        g.store(c[0], 64, next);
        let half = g.constant(m.periods[clock] - m.periods[clock] / 2, 64);
        let fall = g.binary(64, now, BinaryOp::Add, half);
        g.store(c[1], 64, fall);
        put(g, c[2], 1);
        for p in &m.processes {
            let waiting = equals_slot(g, p[0], 1);
            let this = equals_slot(g, p[2], clock as u64);
            let waiting = g.binary(1, waiting, BinaryOp::And, this);
            let decrement = g.b.new_block();
            let after = g.b.new_block();
            branch(g, waiting, decrement, after);
            g.b.switch_to_block(decrement);
            let left = g.load(p[1], 64);
            let one = g.constant(1, 64);
            let left = g.binary(64, left, BinaryOp::Sub, one);
            g.store(p[1], 64, left);
            let last = g.equals(left, 0);
            let release = g.b.new_block();
            branch(g, last, release, after);
            g.b.switch_to_block(release);
            put(g, p[0], 3);
            g.store(p[3], 64, next);
            let waiters = g.load(c[3], 64);
            let waiters = g.binary(64, waiters, BinaryOp::Sub, one);
            g.store(c[3], 64, waiters);
            jump(g, after);
            g.b.switch_to_block(after);
        }
        jump(g, skip);
        g.b.switch_to_block(skip);
    }
    let one = g.constant(1, 64);
    let zero = g.constant(0, 64);
    let add = choose(g, rising, one, zero);
    let ticks = g.binary(64, ticks, BinaryOp::Add, add);
    g.store(m.control[TB_TICKS], 64, ticks);
}

/// Store `value` to a one-signal reset and mark the design dirty.
fn write_reset(g: &mut Generator<'_>, signal: &SemanticSignal<AbsoluteAddr>, value: u8) {
    let width = signal.width.max(1);
    let value = g.constant(u64::from(value), width);
    g.store(signal.address, width, value);
    let dirty = g.constant(1, 8);
    g.store(g.slots.dirty, 8, dirty);
}

/// What the phases of the testbench unit share: the program and its
/// testbench, and the blocks the phases meet at.
struct Bench<'a> {
    program: &'a LaidOutProgram,
    tb: &'a TestbenchProgram<AbsoluteAddr>,
    m: &'a Meta,
    slots: &'a SchedulerSlots<AbsoluteAddr>,
    deferred: bool,
    /// The capacity of the runtime event buffer.
    capacity: usize,
    start: BlockId,
    edge: BlockId,
    after_edges: BlockId,
    accounted: BlockId,
    end: BlockId,
    done: BlockId,
    limited: BlockId,
    overflow: BlockId,
    safe: BlockId,
    finish: BlockId,
    finished: BlockId,
    /// The blocks of each process, by process.
    release_check: Vec<BlockId>,
    run: Vec<BlockId>,
    pick: Vec<BlockId>,
    released: Vec<BlockId>,
    save: Vec<BlockId>,
}

fn generate(
    program: &LaidOutProgram,
    tb: &TestbenchProgram<AbsoluteAddr>,
    m: &Meta,
    slots: &SchedulerSlots<AbsoluteAddr>,
    deferred: bool,
) -> Unit {
    let capacity = program.layout().runtime_event_capacity;
    let mut b = Builder::new();
    let comb = b.new_block();
    let reads = HashSet::default();
    let finish_sites = program
        .runtime
        .runtime_schema
        .runtime_event_sites
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.kind, RuntimeEventKind::Finish | RuntimeEventKind::Stop))
        .map(|(i, _)| i as u32)
        .collect();
    let mut cones = Cones {
        observed: !program.runtime.runtime_schema.comb_observers.is_empty(),
        slicer: CombSlicer::new(&program.sir.updates.observe, program.shared_storage()),
        size: program
            .sir
            .updates
            .observe
            .iter()
            .map(|unit| instructions(unit).count())
            .sum(),
        stateful: program
            .sir
            .updates
            .retained
            .iter()
            .flatten()
            .map(|target| target.absolute_addr())
            .collect(),
        known: HashMap::default(),
    };
    let observer_service = cfg!(all(target_arch = "x86_64", not(feature = "arm64-codegen")))
        .then(|| {
            program
                .runtime
                .runtime_schema
                .extern_functions
                .iter()
                .position(|f| f.name == crate::simulator::native_io::SYMBOL)
        })
        .flatten()
        .map(|i| i as u32);
    let observers = observer_service
        .map(|_| observers::Observers::new(program))
        .filter(|observers| !observers.groups.is_empty());
    let mut g = Generator {
        inlined_instructions: 0,
        constant_block: None,
        constants: HashMap::default(),
        program,
        nbas: None,
        observers: observers.as_ref(),
        observer_service,
        outlined: None,
        outline_base: 0,
        b,
        slots,
        finish_sites: &finish_sites,
        exits: vec![],
        event_copy_syncs: Vec::new(),
        event_copy_level_syncs: Vec::new(),
        event_copy_multi_pass: false,
        settle_reads: Some(&reads),
        incremental: None,
        partitioned_glue: None,
        shared: program.shared_storage(),
        settle_can_finish: false,
        comb,
        continuations: vec![],
        eager: None,
        eager_continuations: vec![],
        four_state: program
            .layout()
            .four_state
            .then_some(&program.layout().is_4states),
        // The unit judges no event masks; they keep the slot's width.
        event_bits: program
            .layout()
            .widths
            .get(&slots.levels)
            .copied()
            .unwrap_or(SCHEDULER_TIME_WIDTH),
        ready_bits: program.layout().widths[&slots.ready],
        cont_bits: program.layout().widths[&slots.cont],
        // The unit drains its own events (`resume_after_events`).
        event_batch: None,
        profile: None,
        role: "testbench".into(),
        block_roles: Vec::new(),
        wait_bodies: None,
        scans: HashMap::default(),
    };
    let initialize = g.b.new_block();
    let start = g.b.new_block();
    let edge = g.b.new_block();
    let after_edges = g.b.new_block();
    let accounted = g.b.new_block();
    let end = g.b.new_block();
    let done = g.b.new_block();
    let limited = g.b.new_block();
    let overflow = g.b.new_block();
    let safe = g.b.new_block();
    let finish = g.b.new_block();
    let finished = g.b.new_block();
    let release_check: Vec<_> = m.processes.iter().map(|_| g.b.new_block()).collect();
    let run: Vec<_> = m.processes.iter().map(|_| g.b.new_block()).collect();
    let pick: Vec<_> = m.processes.iter().map(|_| g.b.new_block()).collect();
    let released: Vec<_> = m.processes.iter().map(|_| g.b.new_block()).collect();
    let save: Vec<_> = m.processes.iter().map(|_| g.b.new_block()).collect();
    let mut cases = vec![
        SIRSwitchCase {
            value: u64::MAX.into(),
            target: initialize,
        },
        SIRSwitchCase {
            value: 0u64.into(),
            target: start,
        },
        SIRSwitchCase {
            value: 1u64.into(),
            target: after_edges,
        },
        SIRSwitchCase {
            value: PUBLISHED.into(),
            target: accounted,
        },
    ];
    for (i, &r) in run.iter().enumerate() {
        cases.push(SIRSwitchCase {
            value: (2 + 2 * i as u64).into(),
            target: r,
        });
        cases.push(SIRSwitchCase {
            value: (3 + 2 * i as u64).into(),
            target: released[i],
        });
    }
    for (i, &target) in save.iter().enumerate() {
        cases.push(SIRSwitchCase {
            value: (2 + 2 * run.len() as u64 + i as u64).into(),
            target,
        });
    }
    let phase = g.load(m.control[TB_PHASE], 64);
    dispatch(&mut g, phase, cases, overflow);

    g.b.switch_to_block(initialize);
    for locals in &m.locals {
        for &(source, saved) in locals {
            copy(&mut g, program, source, saved);
        }
    }
    jump(&mut g, start);
    g.b.switch_to_block(start);
    let now = g.load(m.control[TB_NOW], 64);
    g.store(m.control[TB_REPORT_TIME], 64, now);
    for &(source, saved) in &m.baselines {
        copy(&mut g, program, source, saved);
    }
    jump(&mut g, release_check.first().copied().unwrap_or(edge));

    let cx = Bench {
        program,
        tb,
        m,
        slots,
        deferred,
        capacity,
        start,
        edge,
        after_edges,
        accounted,
        end,
        done,
        limited,
        overflow,
        safe,
        finish,
        finished,
        release_check,
        run,
        pick,
        released,
        save,
    };
    for (i, kernel) in tb.kernels().iter().enumerate() {
        process::generate_process(&mut g, &cx, &mut cones, i, kernel);
    }

    generate_edges(&mut g, &cx, &mut cones);
    generate_advance(&mut g, &cx);
    for (block, code) in [
        (done, TB_DONE),
        (finished, TB_FINISHED),
        (limited, TB_LIMITED),
        (overflow, TB_OVERFLOW),
        (safe, TB_SAFEPOINT),
        (finish, TB_SAFEPOINT),
    ] {
        g.b.switch_to_block(block);
        put(&mut g, m.control[TB_EXIT], code);
        g.b.seal_block(SIRTerminator::Return);
    }
    emit_settle(&mut g, m, &program.sir.updates.observe, finish, overflow);
    let mut unit = g.finish();
    count_events(&mut unit, m);
    unit
}

/// The edges of a time step: run by the shared scheduler's unit inlined
/// here when the unit may judge them, by the host otherwise.
/// A started clock counts its own rising edges, including those coincident
/// with another clock. Check its bound before executing any edge of a slot.
fn check_generators(g: &mut Generator<'_>, m: &Meta) {
    if m.generators.is_empty() {
        return;
    }
    let ticks = g.load(m.control[TB_TICKS], 64);
    let limit = g.load(m.control[TB_LIMIT], 64);
    let active = g.binary(1, ticks, BinaryOp::LtU, limit);
    let running = equals_slot(g, m.control[TB_STOPPED], 0);
    let active = g.binary(1, active, BinaryOp::And, running);
    let now = g.load(m.control[TB_NOW], 64);
    for (index, generator) in m.generators.iter().enumerate() {
        let next = g.load(m.clocks[generator.clock][0], 64);
        let due = g.binary(1, next, BinaryOp::Eq, now);
        let enabled = equals_slot(g, generator.enabled, 1);
        let due = g.binary(1, due, BinaryOp::And, enabled);
        let due = g.binary(1, due, BinaryOp::And, active);
        let fire = g.b.new_block();
        let exhausted = g.b.new_block();
        let count = g.b.new_block();
        let done = g.b.new_block();
        branch(g, due, fire, done);
        g.b.switch_to_block(fire);
        let cycles = g.load(generator.cycles, 64);
        let limit = g.load(generator.limit, 64);
        let at_limit = g.binary(1, cycles, BinaryOp::Eq, limit);
        branch(g, at_limit, exhausted, count);
        g.b.switch_to_block(exhausted);
        put(g, m.control[TB_CURRENT], index as u64);
        put(g, m.control[TB_EXIT], TB_CLOCK_LIMIT);
        g.b.seal_block(SIRTerminator::Return);
        g.b.switch_to_block(count);
        let one = g.constant(1, 64);
        let cycles = g.binary(64, cycles, BinaryOp::Add, one);
        g.store(generator.cycles, 64, cycles);
        jump(g, done);
        g.b.switch_to_block(done);
    }
}

fn generate_edges(g: &mut Generator<'_>, cx: &Bench<'_>, cones: &mut Cones<'_>) {
    let &Bench {
        program,
        m,
        slots,
        deferred,
        edge,
        after_edges,
        overflow,
        finish,
        ..
    } = cx;
    // Edge execution yields to the runtime only when observers require it.
    // Its continuation is independent of TB process continuations.
    g.b.switch_to_block(edge);
    check_generators(g, m);
    let host_edges = g.b.new_block();
    let publish = g.b.new_block();
    let schema = program.runtime.runtime_schema.scheduler.as_ref().unwrap();
    let positions: Option<Vec<_>> = m
        .events
        .iter()
        .map(|event| {
            schema.clocks.iter().position(|a| {
                program.layout().offsets.get(a) == program.layout().offsets.get(event)
            })
        })
        .collect();
    if let (Some(unit), Some(positions)) = (schema.unit, positions) {
        // A scheduler that defers settles finds a pending one itself, but
        // the edges it and this unit judge need the levels of the event
        // signals: compute those (the part of the settle they need, or the
        // settle), or require a settled design.
        let events = &program.design.events;
        let mut allowed = if deferred {
            // Only the sources' baselines are compared below.
            let levels: Vec<AbsoluteAddr> = schema
                .events
                .iter()
                .chain(
                    m.baselines
                        .iter()
                        .map(|(source, _)| source)
                        .filter(|&&source| events.canonical(source) == source),
                )
                .copied()
                .collect();
            let judge = g.b.new_block();
            match cones.cone(&levels) {
                Some(units) => {
                    let dirty = g.load(slots.dirty, 8);
                    let clean = g.equals(dirty, 0);
                    let compute = g.b.new_block();
                    branch(g, clean, judge, compute);
                    g.b.switch_to_block(compute);
                    for unit in &units {
                        g.inline(unit, finish);
                    }
                    jump(g, judge);
                }
                None => settle_then(g, m, judge),
            }
            g.b.switch_to_block(judge);
            let host = equals_slot(g, m.control[TB_NATIVE_EDGES], 0);
            let one = g.constant(1, 1);
            g.binary(1, host, BinaryOp::Xor, one)
        } else {
            // Settle what the TB wrote here, as the host would before the
            // edges, unless observers keep the edges in the host.
            let host = equals_slot(g, m.control[TB_NATIVE_EDGES], 0);
            let settle = g.b.new_block();
            branch(g, host, host_edges, settle);
            g.b.switch_to_block(settle);
            let judge = g.b.new_block();
            settle_then(g, m, judge);
            g.b.switch_to_block(judge);
            g.constant(1, 1)
        };
        // A TB write that moves an event shows in its own signal, derived
        // clocks included. An alias, such as a port copying a clock, only
        // follows it, and while a settle is pending its baseline was saved
        // before the copy caught up.
        let offsets = &program.layout().offsets;
        // The resets the TB wrote since the baselines: their writes become
        // edges of their clock slots, applied with the clocks due now.
        let mut resets = vec![];
        for &(source, saved) in m
            .baselines
            .iter()
            .filter(|(source, _)| events.canonical(*source) == *source)
        {
            let before = g.signal_level(saved);
            let current = g.signal_level(source);
            let reset = (!m
                .events
                .iter()
                .any(|e| offsets.get(e) == offsets.get(&source)))
            .then(|| {
                schema
                    .clocks
                    .iter()
                    .position(|a| offsets.get(a) == offsets.get(&source))
            })
            .flatten();
            if let Some(bit) = reset {
                let moved = g.binary(1, before, BinaryOp::Ne, current);
                // A reset that moves to or from an unknown level keeps its
                // edges in the host: a clock slot has known levels only.
                let (_, unknown_before) = g.level_planes(before);
                let (current, unknown_current) = g.level_planes(current);
                if let (Some(a), Some(b)) = (unknown_before, unknown_current) {
                    let unknown = g.binary(1, a, BinaryOp::Or, b);
                    let unknown = g.binary(1, unknown, BinaryOp::And, moved);
                    let known = g.equals(unknown, 0);
                    allowed = g.binary(1, allowed, BinaryOp::And, known);
                }
                resets.push((source, saved, moved, current, bit));
                continue;
            }
            let same = g.binary(1, before, BinaryOp::Eq, current);
            allowed = g.binary(1, allowed, BinaryOp::And, same);
        }
        let now = g.load(m.control[TB_NOW], 64);
        let last = g.equals(now, u64::MAX);
        let safe_time = g.equals(last, 0);
        allowed = g.binary(1, allowed, BinaryOp::And, safe_time);
        let native = g.b.new_block();
        branch(g, allowed, native, host_edges);
        g.b.switch_to_block(native);
        let now = g.load(m.control[TB_NOW], 64);
        let ticks = g.load(m.control[TB_TICKS], 64);
        let limit = g.load(m.control[TB_LIMIT], 64);
        let active = g.binary(1, ticks, BinaryOp::LtU, limit);
        let running = equals_slot(g, m.control[TB_STOPPED], 0);
        let active = g.binary(1, active, BinaryOp::And, running);
        // Clock positions are independent of process-ready bits. Clear and
        // populate the complete slots, including clocks above bit 63.
        let clock_bits = program.layout().widths[&slots.clock_armed];
        let mut armed = g.constant(0, clock_bits);
        let mut values = g.constant(0, clock_bits);
        for (c, &bit) in m.clocks.iter().zip(&positions) {
            let enabled = waited_on(g, c);
            let next = g.load(c[0], 64);
            let rise = g.binary(1, next, BinaryOp::Eq, now);
            let rise = g.binary(1, rise, BinaryOp::And, enabled);
            let rise = g.binary(1, rise, BinaryOp::And, active);
            let falling = equals_slot(g, c[2], 1);
            let next = g.load(c[1], 64);
            let fall = g.binary(1, next, BinaryOp::Eq, now);
            let fall = g.binary(1, fall, BinaryOp::And, falling);
            let due = g.binary(1, rise, BinaryOp::Or, fall);
            let set = g.bit_of(due, bit, clock_bits);
            armed = g.binary(clock_bits, armed, BinaryOp::Or, set);
            let set = g.bit_of(rise, bit, clock_bits);
            values = g.binary(clock_bits, values, BinaryOp::Or, set);
            g.store_at(slots.clock_next, bit * 64, 64, now);
            let two = g.constant(2, 64);
            g.store_at(slots.clock_period, bit * 64, 64, two);
        }
        for &(_, _, moved, current, bit) in &resets {
            let set = g.bit_of(moved, bit, clock_bits);
            armed = g.binary(clock_bits, armed, BinaryOp::Or, set);
            let rises = g.binary(1, moved, BinaryOp::And, current);
            let set = g.bit_of(rises, bit, clock_bits);
            values = g.binary(clock_bits, values, BinaryOp::Or, set);
            g.store_at(slots.clock_next, bit * 64, 64, now);
            let two = g.constant(2, 64);
            g.store_at(slots.clock_period, bit * 64, 64, two);
        }
        // Without an edge due, the moved events were judged above: the
        // time step has nothing more to evaluate.
        let none = g.equals(armed, 0);
        let invoke = g.b.new_block();
        branch(g, none, publish, invoke);
        g.b.switch_to_block(invoke);
        // The slot sees each moved reset at its level before the write.
        for &(source, saved, ..) in &resets {
            copy(g, program, saved, source);
        }
        g.store(slots.clock_armed, clock_bits, armed);
        g.store(slots.clock_value, clock_bits, values);
        g.store(slots.limit, 64, now);
        put(g, slots.count, 0);
        put(g, slots.budget, u64::MAX);
        put(g, slots.events, 0);
        let zero = g.constant(0, g.ready_bits);
        g.store(slots.ready, g.ready_bits, zero);
        let zero = g.constant(0, 8);
        g.store(slots.exit, 8, zero);
        g.store(slots.finish, 8, zero);
        let defer = g.constant(u64::from(deferred), 8);
        g.store(slots.defer_limit_settle, 8, defer);
        g.b.inline_execution_unit(&program.sir.processes[unit]);
        let zero = g.constant(0, 8);
        g.store(slots.defer_limit_settle, 8, zero);
        let exit = g.load(slots.exit, 8);
        let limit = g.equals(exit, SchedulerExit::Limit as u64);
        let finished = g.equals(exit, SchedulerExit::Finish as u64);
        let ok = g.binary(1, limit, BinaryOp::Or, finished);
        branch(g, ok, publish, overflow);
        // A waveform records each time step: the host dumps it once the
        // step's edges are accounted for, so that its reports and a
        // `$finish` see this step's tick, then the run continues.
        g.b.switch_to_block(publish);
        let record = equals_slot(g, m.control[TB_NATIVE_EDGES], TB_EDGES_PUBLISHED);
        let dump = g.b.new_block();
        branch(g, record, dump, after_edges);
        g.b.switch_to_block(dump);
        account_edges(g, m, overflow);
        put(g, m.control[TB_PHASE], PUBLISHED);
        put(g, m.control[TB_EXIT], TB_PUBLISH);
        g.b.seal_block(SIRTerminator::Return);
    } else {
        jump(g, host_edges);
    }
    g.b.switch_to_block(host_edges);
    put(g, m.control[TB_PHASE], 1);
    put(g, m.control[TB_EXIT], TB_EDGES);
    g.b.seal_block(SIRTerminator::Return);
}

/// After the edges of a time step: account for them, end the run when it
/// finished, stopped or completed, or advance to the next time.
fn generate_advance(g: &mut Generator<'_>, cx: &Bench<'_>) {
    let &Bench {
        m,
        slots,
        capacity,
        start,
        after_edges,
        accounted,
        end,
        done,
        limited,
        overflow,
        safe,
        finish,
        finished,
        ..
    } = cx;
    g.b.switch_to_block(after_edges);
    account_edges(g, m, overflow);
    jump(g, accounted);
    g.b.switch_to_block(accounted);
    // A `$finish` the design recorded in the edges ends the run after this
    // time's edges, for the host to drain it.
    let design_finished = g.load(slots.finish, 8);
    let zero = g.constant(0, 8);
    g.store(slots.finish, 8, zero);
    let design_finished = g.binary(1, design_finished, BinaryOp::Ne, zero);
    branch(g, design_finished, finish, end);
    g.b.switch_to_block(end);
    let stopped = equals_slot(g, m.control[TB_STOPPED], 1);
    let check_done = g.b.new_block();
    branch(g, stopped, finished, check_done);
    g.b.switch_to_block(check_done);
    let mut complete = g.constant(1, 1);
    for generator in &m.generators {
        let idle = equals_slot(g, generator.enabled, 0);
        complete = g.binary(1, complete, BinaryOp::And, idle);
    }
    for p in &m.processes {
        let is_done = equals_slot(g, p[0], 2);
        complete = g.binary(1, complete, BinaryOp::And, is_done);
    }
    let advance = g.b.new_block();
    branch(g, complete, done, advance);
    g.b.switch_to_block(advance);
    let ticks = g.load(m.control[TB_TICKS], 64);
    let limit = g.load(m.control[TB_LIMIT], 64);
    let active = g.binary(1, ticks, BinaryOp::LtU, limit);
    let running = equals_slot(g, m.control[TB_STOPPED], 0);
    let active = g.binary(1, active, BinaryOp::And, running);
    let mut next = g.constant(u64::MAX, 64);
    let mut pending = g.constant(0, 1);
    for c in &m.clocks {
        let enabled = waited_on(g, c);
        let enabled = g.binary(1, enabled, BinaryOp::And, active);
        let rise = g.load(c[0], 64);
        let earlier = g.binary(1, rise, BinaryOp::LtU, next);
        let choose_rise = g.binary(1, earlier, BinaryOp::And, enabled);
        next = choose(g, choose_rise, rise, next);
        pending = g.binary(1, pending, BinaryOp::Or, enabled);
        let armed = equals_slot(g, c[2], 1);
        let fall = g.load(c[1], 64);
        let earlier = g.binary(1, fall, BinaryOp::LtU, next);
        let choose_fall = g.binary(1, earlier, BinaryOp::And, armed);
        next = choose(g, choose_fall, fall, next);
        pending = g.binary(1, pending, BinaryOp::Or, armed);
    }
    for p in &m.processes {
        let releasing = equals_slot(g, p[0], 3);
        let wake = g.load(p[3], 64);
        let earlier = g.binary(1, wake, BinaryOp::LtU, next);
        let take = g.binary(1, releasing, BinaryOp::And, earlier);
        next = choose(g, take, wake, next);
        pending = g.binary(1, pending, BinaryOp::Or, releasing);
    }
    let advance = g.b.new_block();
    branch(g, pending, advance, limited);
    g.b.switch_to_block(advance);
    // Give the events of this time its report time before the next one,
    // and let the host drain them before the buffer can overflow.
    let unmarked = equals_slot(g, m.control[TB_UNMARKED], 0);
    let marked = g.b.new_block();
    let label = g.b.new_block();
    branch(g, unmarked, marked, label);
    g.b.switch_to_block(label);
    mark(g, m);
    jump(g, marked);
    g.b.switch_to_block(marked);
    g.store(m.control[TB_NOW], 64, next);
    put(g, m.control[TB_PHASE], 0);
    let due = drain_due(g, m, capacity);
    let budget = g.load(m.control[TB_BUDGET], 64);
    let one = g.constant(1, 64);
    let budget = g.binary(64, budget, BinaryOp::Sub, one);
    g.store(m.control[TB_BUDGET], 64, budget);
    let exhausted = g.equals(budget, 0);
    let exhausted = g.binary(1, exhausted, BinaryOp::Or, due);
    branch(g, exhausted, safe, start);
}

/// Outlined kernels are shared with the ordinary timed scheduler. A kernel
/// that emits records needs its own counted entry when called from the TB,
/// so the next marker and drain see exactly the records it produced.
fn bind_recording_callees(unit: &mut Unit, callees: &mut Vec<Unit>, m: &Meta) {
    if callees.is_empty() {
        return;
    }
    let mut bindings = HashMap::default();
    for instruction in unit
        .blocks
        .values_mut()
        .flat_map(|block| &mut block.instructions)
    {
        let SIRInstruction::ExternCall { func, .. } = instruction else {
            continue;
        };
        let Some(index) = celox_sir::extern_abi::native_kernel_index(*func)
            .and_then(|slot| slot.checked_sub(CALLEE_PLACEHOLDER))
        else {
            continue;
        };
        *func = *bindings.entry(index).or_insert_with(|| {
            let body = &callees[index as usize];
            if !instructions(body).any(|inst| matches!(inst, SIRInstruction::RuntimeEvent { site_id, .. } if Some(*site_id) != m.marker_site)) {
                return *func;
            }
            let mut counted = body.clone();
            count_events(&mut counted, m);
            let slot = callees.len() as u32;
            callees.push(counted);
            celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG | (CALLEE_PLACEHOLDER + slot)
        });
    }
}

fn count_events(unit: &mut Unit, m: &Meta) {
    // Count the events each record leaves for a marker and for the host's
    // next drain. Markers count themselves.
    let mut next = unit.register_map.keys().map(|r| r.0).max().unwrap_or(0) + 1;
    let mut register = |unit: &mut Unit| {
        let r = RegisterId(next);
        next += 1;
        unit.register_map.insert(
            r,
            celox_sir::RegisterType::Bit {
                width: 64,
                signed: false,
            },
        );
        r
    };
    let ids: Vec<_> = unit.blocks.keys().copied().collect();
    for id in ids {
        let old = std::mem::take(&mut unit.blocks.get_mut(&id).unwrap().instructions);
        let mut instructions = Vec::with_capacity(old.len());
        for instruction in old {
            let event = matches!(&instruction, SIRInstruction::RuntimeEvent { site_id, .. }
                if Some(*site_id) != m.marker_site);
            instructions.push(instruction);
            if event {
                let one = register(unit);
                instructions.push(SIRInstruction::Imm(one, SIRValue::new(1u64)));
                for slot in [m.control[TB_UNMARKED], m.control[TB_PENDING]] {
                    let count = register(unit);
                    let sum = register(unit);
                    instructions.push(SIRInstruction::Load(
                        count,
                        stable(slot),
                        SIROffset::Static(0),
                        64,
                    ));
                    instructions.push(SIRInstruction::Binary(sum, count, BinaryOp::Add, one));
                    instructions.push(SIRInstruction::Store(
                        stable(slot),
                        SIROffset::Static(0),
                        64,
                        sum,
                        vec![],
                        vec![],
                    ));
                }
            }
        }
        unit.blocks.get_mut(&id).unwrap().instructions = instructions;
    }
}
