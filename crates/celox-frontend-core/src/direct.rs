//! Typed expressions and statements for interpreting RTL directly.
//! Signal indices are local to the elaborated top, in declaration order.

use crate::{HashMap, VariableInfo};
use celox_design::{
    BinaryOp, InitialStateValue, ProcessKind, ProcessOrigin, RuntimeEventSite, TimePrecision,
    TimeScale, UnaryOp,
};
use num_bigint::BigUint;

mod array_link;
mod edges;
mod instance;
mod wiring;
mod writers;
pub use instance::Instance;

/// The initialization stream and each SV process use the same 32-bit LCG.
pub const URANDOM_MULTIPLIER: u32 = 1_664_525;
pub const URANDOM_INCREMENT: u32 = 1_013_904_223;

#[derive(Default, Debug)]
pub struct Plan {
    pub name: String,
    pub testbench_random_seed: Option<u64>,
    pub precision: TimePrecision,
    pub scale: TimeScale,
    pub variables: Vec<VariableInfo>,
    pub instances: Vec<Instance>,
    pub aliases: HashMap<usize, usize>,
    /// Package imports waiting for the design's shared storage to be linked.
    pub imports: Vec<(usize, String, String)>,
    /// Source names on other instances that denote an existing slot.
    pub bindings: HashMap<usize, usize>,
    pub initial: Vec<InitialStateValue<usize>>,
    /// Constant initializer blocks for untimed hosts. These run once after
    /// declaration defaults and cannot suspend or observe external inputs.
    pub startup: Vec<Vec<Action>>,
    /// Source and preponed copy of each sampled static signal.
    pub sample_shadows: Vec<(usize, usize)>,
    pub comb: Vec<Stmt>,
    pub ff: Vec<(usize, Vec<Stmt>)>,
    pub reset_clock_map: HashMap<usize, usize>,
    pub sites: Vec<RuntimeEventSite>,
    pub processes: Vec<Process>,
    /// Automatic functions keyed by a local signal unique to the declaration.
    pub functions: HashMap<usize, Function>,
    /// Non-local destinations written by functions invoked from timed processes.
    pub call_writes: Vec<usize>,
}

#[derive(Debug)]
pub struct Function {
    pub locals: Vec<usize>,
    pub parameters: Vec<usize>,
    pub result: Option<usize>,
    pub body: Vec<FunctionStep>,
}

/// Control flow within an automatic call. A return crosses all enclosing
/// loops, while break and continue belong to the innermost loop only.
#[derive(Debug)]
pub enum FunctionStep {
    Execute(Stmt),
    Named(u64, Vec<Self>),
    Disable(u64),
    If(Expr, Vec<Self>, Vec<Self>),
    /// A case evaluates the selector exactly once, then the labels in order.
    Case(Expr, Vec<(Vec<Expr>, Vec<Self>)>, Vec<Self>),
    Loop(LoopTest, Vec<Self>, Vec<Self>),
    Return,
    Break,
    Continue,
}

#[derive(Debug)]
pub enum LoopTest {
    Before(Expr),
    After(Expr),
    Repeat(Expr),
    Always,
}

impl FunctionStep {
    pub fn accesses(&self, read: &mut impl FnMut(Input), write: &mut impl FnMut(usize)) {
        let (first, second) = match self {
            Self::Execute(s) => return s.accesses(read, write),
            Self::If(e, yes, no) => {
                e.inputs(read);
                (yes, no)
            }
            Self::Case(selector, arms, default) => {
                selector.inputs(read);
                for (labels, body) in arms {
                    for label in labels {
                        label.inputs(read);
                    }
                    for stmt in body {
                        stmt.accesses(read, write);
                    }
                }
                for stmt in default {
                    stmt.accesses(read, write);
                }
                return;
            }
            Self::Loop(test, body, step) => {
                match test {
                    LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                        e.inputs(read)
                    }
                    LoopTest::Always => {}
                }
                (body, step)
            }
            Self::Named(_, body) => {
                for step in body {
                    step.accesses(read, write);
                }
                return;
            }
            Self::Disable(_) | Self::Return | Self::Break | Self::Continue => return,
        };
        for stmt in first.iter().chain(second) {
            stmt.accesses(read, write);
        }
    }
}

#[derive(Debug)]
pub struct Frame {
    pub observe_writes: bool,
    /// Wait site and term positions that carry a sampled event handle.
    pub named: Vec<(usize, usize)>,
    /// Wait site, term and the probe for an iff condition.
    pub gates: Vec<(usize, usize, usize)>,
    pub requests: Vec<celox_design::HostRequestSite<usize>>,
    pub locals: Vec<(usize, String)>,
    pub private: Vec<usize>,
    pub seed: u32,
}

#[derive(Debug)]
pub struct Process {
    /// Source process index for the portable SystemVerilog process layout.
    pub sv_index: Option<usize>,
    /// Signal containing the absolute timeout for a level wait.
    pub deadline: Option<usize>,
    pub assertion: bool,
    /// First initial process of the owning program instance. Its status
    /// slot identifies the reactive processes that end together on $exit.
    pub program: Option<usize>,
    pub frame: Option<Frame>,
    pub origin: ProcessOrigin,
    pub kind: ProcessKind,
    pub actions: Vec<Action>,
    pub repeats: bool,
    pub waits: Vec<Vec<(usize, celox_design::CounterKind)>>,
}

impl Process {
    // A fork reserves consecutive entries for its children, followed by
    // the parent. Other actions suspend at the following instruction.
    pub fn continuations(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(0).chain(self.actions.iter().enumerate().flat_map(|(pc, action)| {
            let entries = match action {
                Action::Fork { count, .. } => usize::from(*count) + 1,
                Action::Probe(..) => 1,
                // SV reserves both staged and queued NBA entries.
                Action::Nonblocking(..) if self.sv_index.is_some() => 2,
                Action::Yield
                | Action::DeferActive
                | Action::AssertionRegion { .. }
                | Action::Host(_)
                | Action::Local(_)
                | Action::WaitFork
                | Action::DisableFork
                | Action::Delay(_)
                | Action::Pause(..)
                | Action::Wait(_)
                | Action::LevelWait(_)
                | Action::Nonblocking(..)
                | Action::Testbench(_) => 1,
                _ => 0,
            };
            let start = if self.sv_index.is_some() && matches!(action, Action::Nonblocking(..)) {
                pc
            } else {
                pc + 1
            };
            start..start + entries
        }))
    }

    pub fn loop_entries(&self) -> impl Iterator<Item = usize> + '_ {
        self.actions
            .iter()
            .enumerate()
            .filter_map(|(pc, a)| match a {
                Action::Jump(target) if *target <= pc => Some(*target),
                _ => None,
            })
    }
}

#[derive(Debug)]
pub enum Action {
    /// Evaluate a call for its effects, discarding the result.
    Eval(Expr),
    Assign(usize, Expr),
    /// Refresh the private continuous expression of an event wait before
    /// the scheduler takes its baseline, including this process's writes.
    Sample(usize, Expr),
    Delay(u64),
    /// Delay in ticks, resuming in the inactive region on zero when true.
    Pause(Expr, bool),
    /// Destination, bit position, width, value, delay in ticks and
    /// optional character index for byte updates on a string.
    Nonblocking(
        usize,
        Sample<usize>,
        usize,
        Expr,
        Sample<u64>,
        Option<Box<Expr>>,
    ),
    Finish,
    Exit,
    /// The next count actions jump to child bodies, followed by the
    /// parent's jump past the bodies. These are adjacent resume points.
    Fork {
        count: u16,
        join: celox_design::ForkJoin,
        unseeded: bool,
    },
    EndChild,
    Yield,
    DeferActive,
    AssertionRegion {
        reactive: bool,
    },
    NewEvent(usize),
    Host(u64),
    /// Sample a pure expression in this activation. The runtime may invoke
    /// this action alone while the rest of the activation is suspended.
    Probe(usize, Expr),
    Local(usize),
    WaitFork,
    DisableFork,
    Wait(usize),
    /// Retest the predicate on process::resume, even if no new event arrives.
    LevelWait(usize),
    Execute(Stmt),
    IfFalse(Expr, usize),
    Jump(usize),
    Emit(usize, Vec<Expr>),
    Testbench(Request),
}

/// A position or delay captured with the RHS when a process issues an NBA.
/// Only dynamic operands require slots in the simulation image.
#[derive(Clone, Debug)]
pub enum Sample<T> {
    Fixed(T),
    Dynamic(Box<Expr>),
}

/// A continuation serviced by the host's cycle-based testbench runner.
#[derive(Debug)]
pub enum Request {
    Resource(Box<ResourceCall>),
    NonProgressingLoop,
    Settle,
    Written(usize),
    Next {
        clock: usize,
        cycles: u64,
        period: u64,
    },
    Reset {
        signal: usize,
        clock: usize,
        cycles: u64,
        period: u64,
        low: bool,
    },
    Assert {
        site: usize,
        args: Vec<Expr>,
        value: Expr,
        keep_going: bool,
        location: Option<(String, u32, u32)>,
    },
    Display {
        site: usize,
        args: Vec<Expr>,
    },
    Finish,
}

/// The host owns these resources across all processes of one instance.
#[derive(Debug)]
pub struct ResourceCall {
    pub handle: String,
    pub method: ResourceMethod,
    pub ret: Option<celox_testbench::TestbenchTarget<usize, Expr>>,
}

#[derive(Debug)]
pub enum ResourceMethod {
    Queue {
        op: celox_testbench::QueueOp,
        value: Option<Expr>,
        width: u32,
        signed: bool,
        four_state: bool,
        capacity: u32,
    },
    RandomSeed(Expr),
    RandomGet {
        width: u32,
        signed: bool,
        range: Option<(Expr, Expr)>,
    },
    RandomGetSeed,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Eval(Expr),
    Assign(usize, Expr),
    /// Destination, bit offset, write width and RHS.
    Store(usize, Expr, usize, Expr),
    Block(Vec<Stmt>),
    /// Nonlocal writes are visible inside the call during FF sampling.
    Call(Vec<Stmt>),
    /// A display or write issued while sampling a clocked procedure.
    Emit(usize, Vec<Expr>),
    /// A top-level procedure triggered by changes of (signal, lsb, width).
    /// Its targets retain their values when the body does not assign them.
    /// Retained always_comb procedures supply the first persistent state
    /// slot (initialization bit, then a saved value and two occurrence
    /// counters per input). They also run once at time zero.
    OnChange(Vec<(usize, usize, usize)>, Vec<Stmt>, Option<usize>),
    Blocking(Box<Stmt>),
    /// A module-level blocking write made while sampling a clock.
    /// Other processes see it before the inactive region.
    Active(Box<Stmt>),
    /// Evaluate the complete RHS of a concatenated assignment before writing.
    Parallel(Vec<Stmt>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    For(Box<ForLoop>),
    Break,
}

/// A loop with a signed 32-bit induction variable. A subtract
/// step starts at the upper bound and counts down to the lower bound.
#[derive(Clone, Debug)]
pub struct ForLoop {
    pub counter: usize,
    pub start: Expr,
    pub end: Expr,
    pub inclusive: bool,
    pub step: usize,
    pub op: BinaryOp,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub width: usize,
    pub signed: bool,
    pub op: Op,
}

/// Each pattern consumes one value or its bounded endpoints in source order.
#[derive(Clone, Debug)]
pub enum StringPattern {
    Value,
    Range { low: bool, high: bool },
}

/// String operations consume and produce interned handles. A buffer
/// returned by a heap method is frozen within the same expression.
#[derive(Clone, Debug)]
pub enum StringMethod {
    Inside(Box<[StringPattern]>),
    FromHandle,
    FromBits,
    Concat,
    Call { code: u64, freeze: bool },
}

/// A container operation bound to the element layout used by the heap.
/// Updates produce a new handle, which the issuing statement writes back.
#[derive(Clone, Copy, Debug)]
pub enum ContainerMethod {
    Call(u64),
    Literal,
    Keyed {
        default: bool,
    },
    Convert,
    Element,
    Equal {
        case: bool,
    },
    Slice,
    Update {
        opcode: u64,
        back: bool,
        pop: bool,
    },
    Traverse {
        opcode: u64,
        signed: bool,
        key_width: usize,
    },
    Position {
        left: i128,
        right: i128,
    },
    Reduce {
        op: BinaryOp,
        empty_zero: bool,
        associative: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub offset: usize,
    pub width: usize,
    pub four_state: bool,
    pub nullable: bool,
}

#[derive(Clone, Debug)]
pub enum Coverage {
    Register(std::sync::Arc<celox_heap::coverage::TypeDescriptor>),
    New {
        class: u32,
        size: usize,
        handles: Vec<(u32, celox_heap::HandleKind)>,
    },
    Call(u64),
    Write {
        operation: u64,
        slot: u32,
        width: usize,
    },
    Points {
        first: u32,
        count: u32,
    },
    Read {
        filter: bool,
        slot: u32,
        width: usize,
        four_state: bool,
    },
}

#[derive(Clone, Debug)]
pub enum ObjectMethod {
    Coverage(Coverage),
    Heap(u64),
    Register(u32, celox_heap::randomization::Registered),
    StaticBlocks(u32, Vec<(u32, u32)>),
    Solve {
        inputs: usize,
        program: celox_heap::randomization::Program,
        arguments: bool,
    },
    New {
        class: u32,
        size: usize,
        handles: Vec<(u32, celox_heap::HandleKind)>,
    },
    Load(Field),
    Store(Field),
    Copy,
    ClassOf,
    Random {
        range: bool,
    },
    Box {
        size: usize,
        fields: Vec<(Field, Option<celox_heap::HandleKind>)>,
    },
    Unbox(Vec<Field>),
}

#[derive(Clone, Debug)]
pub struct Invocation {
    pub function: usize,
    /// Reference formals and the caller's storage. Multiple formals may
    /// alias the same slot, including through intervening calls.
    pub references: Vec<(usize, usize)>,
    pub arguments: Vec<Expr>,
    /// Destination and value conversion for each output or inout formal.
    pub outputs: Vec<(usize, Expr)>,
    /// Free variables and time read by the function, including nested calls.
    /// These participate in sensitivity and are never evaluated as arguments.
    pub dependencies: Vec<Expr>,
}

/// A range in a streaming concatenation, in most significant first order.
/// Missing elements contribute the default value of their storage type.
#[derive(Clone, Debug)]
pub struct StreamPart {
    pub source: Option<(usize, usize)>,
    pub width: usize,
    pub two_state: bool,
}

#[derive(Clone, Debug)]
pub enum Op {
    Gather(Vec<StreamPart>, Vec<Expr>),
    /// Selector, alternating keys and values, then the default.
    Lookup(Vec<Expr>),
    /// One packed pair of strength endpoints for a pass switch, or
    /// two pairs for channel resolution.
    Channel {
        resistive: bool,
        endpoints: Vec<Expr>,
    },
    Invoke(Box<Invocation>),
    Object(Box<ObjectMethod>, Vec<Expr>),
    Container(ContainerMethod, u64, Vec<Expr>),
    Read(usize),
    Const(BigUint, BigUint),
    /// Intern the bytes in the running simulator's heap.
    String(Vec<u8>),
    StringMethod(StringMethod, Vec<Expr>),
    StringCompare(BinaryOp, Box<Expr>, Box<Expr>),
    /// Rounded unsigned time in the calling scope. Operand is ticks per unit.
    Time(u64),
    /// For a resize (Ident), the result's signedness controls extension.
    Unary(UnaryOp, Box<Expr>),
    /// A positive rounded real repeat count can exceed a machine word.
    RealCount(Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Power(Box<Expr>, Box<Expr>),
    Mux(Box<Expr>, Box<Expr>, Box<Expr>),
    Select(Box<Expr>, usize),
    Slice(Box<Expr>, Box<Expr>),
    Concat(Vec<Expr>),
}

/// Sources used by expressions. Time is provided by the scheduler, not a
/// variable in the declaration table.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    Signal(usize),
    Time,
}

impl Expr {
    pub fn reads(&self, f: &mut impl FnMut(usize)) {
        self.inputs(&mut |input| {
            if let Input::Signal(i) = input {
                f(i);
            }
        });
    }

    pub fn inputs(&self, f: &mut impl FnMut(Input)) {
        self.input_ranges(&mut |input, _| f(input));
    }

    /// A constant selection reads only that range. A dynamic selection
    /// still depends on the whole source, as well as its index.
    fn input_ranges(&self, f: &mut impl FnMut(Input, Option<(usize, usize)>)) {
        match &self.op {
            Op::Read(i) => f(Input::Signal(*i), None),
            Op::Time(_) => f(Input::Time, None),
            Op::String(..) | Op::Const(..) => {}
            Op::Select(a, start) => {
                if let Op::Read(i) = a.op {
                    f(Input::Signal(i), Some((*start, self.width)));
                } else {
                    a.input_ranges(f);
                }
            }
            Op::Unary(_, a) | Op::RealCount(a) => a.input_ranges(f),
            Op::Binary(_, a, b)
            | Op::StringCompare(_, a, b)
            | Op::Power(a, b)
            | Op::Slice(a, b) => {
                a.input_ranges(f);
                b.input_ranges(f);
            }
            Op::Mux(c, a, b) => {
                c.input_ranges(f);
                a.input_ranges(f);
                b.input_ranges(f);
            }
            Op::Invoke(call) => call
                .arguments
                .iter()
                .chain(&call.dependencies)
                .for_each(|e| e.input_ranges(f)),
            Op::Channel {
                endpoints: parts, ..
            }
            | Op::Gather(_, parts)
            | Op::Lookup(parts)
            | Op::Object(_, parts)
            | Op::Container(_, _, parts)
            | Op::StringMethod(_, parts)
            | Op::Concat(parts) => parts.iter().for_each(|p| p.input_ranges(f)),
        }
    }
}

impl Stmt {
    /// The Veryl adapter marks assignments to frame locals as blocking.
    /// They cannot provide an input to another combinational driver.
    pub fn locals(&self, local: &mut impl FnMut(usize)) {
        match self {
            Self::Blocking(stmt) => stmt.visit(&mut |_| {}, local),
            Self::For(spec) => {
                local(spec.counter);
                for stmt in &spec.body {
                    stmt.locals(local);
                }
            }
            Self::If(_, a, b) => {
                for stmt in a.iter().chain(b) {
                    stmt.locals(local);
                }
            }
            Self::Block(body) | Self::Call(body) => {
                for stmt in body {
                    stmt.locals(local);
                }
            }
            _ => {}
        }
    }

    /// Does sampling this clock change visible state before NBA publication?
    pub fn commits_in_active(&self) -> bool {
        match self {
            Self::Active(_) => true,
            Self::If(_, a, b) => a.iter().chain(b).any(Self::commits_in_active),
            Self::For(spec) => spec.body.iter().any(Self::commits_in_active),
            Self::Block(body) | Self::Call(body) | Self::Parallel(body) => {
                body.iter().any(Self::commits_in_active)
            }
            _ => false,
        }
    }

    /// Bits definitely assigned at the end of a blocking process. Branches
    /// contribute only their intersection. A dynamic store can update an
    /// already initialized word but cannot establish complete coverage.
    fn coverage(
        &self,
        vars: &[VariableInfo],
        bits: &mut HashMap<usize, BigUint>,
        external: &mut Vec<usize>,
    ) {
        let mut read = |v: usize, selection: Option<(usize, usize)>| {
            let (offset, width) = selection.unwrap_or((0, vars[v].width));
            let covered = bits.get(&v).is_some_and(|mask| {
                let end = offset.saturating_add(width);
                end <= vars[v].width
                    && (mask.trailing_ones() >= end as u64
                        || offset > 0 && (mask >> offset).trailing_ones() >= width as u64)
            });
            if !covered {
                external.push(v);
            }
        };
        let mut inspect = |expr: &Expr| {
            expr.input_ranges(&mut |input, selection| {
                if let Input::Signal(i) = input {
                    read(i, selection);
                }
            });
        };
        match self {
            Self::Assign(i, e) => {
                inspect(e);
                bits.insert(*i, (BigUint::from(1u8) << vars[*i].width) - 1u8);
            }
            Self::Store(i, lsb, width, e) => {
                inspect(lsb);
                inspect(e);
                if let Op::Const(v, m) = &lsb.op
                    && m == &BigUint::default()
                    && let Ok(offset) = usize::try_from(v)
                    && offset < vars[*i].width
                {
                    *bits.entry(*i).or_default() |=
                        ((BigUint::from(1u8) << *width) - 1u8) << offset;
                }
            }
            Self::For(spec) => {
                // The body may execute zero times, so it cannot establish
                // coverage. The induction variable is local to the loop.
                inspect(&spec.start);
                inspect(&spec.end);
                for stmt in &spec.body {
                    stmt.visit(
                        &mut |i| {
                            if i != spec.counter {
                                read(i, None);
                            }
                        },
                        &mut |_| {},
                    );
                }
                bits.insert(spec.counter, BigUint::from(u32::MAX));
            }
            Self::Eval(e) => inspect(e),
            Self::Emit(_, args) => args.iter().for_each(inspect),
            Self::Break => {}
            Self::Blocking(stmt) | Self::Active(stmt) => stmt.coverage(vars, bits, external),
            // The body may not run. Its inputs and event expression
            // determine evaluation order, but no store is unconditional.
            Self::OnChange(..) => self.visit(&mut |i| read(i, None), &mut |_| {}),
            Self::Block(stmts) | Self::Call(stmts) | Self::Parallel(stmts) => {
                if matches!(self, Self::Parallel(_)) {
                    self.visit(&mut |i| read(i, None), &mut |_| {});
                }
                for s in stmts {
                    s.coverage(vars, bits, external);
                }
            }
            Self::If(e, a, b) => {
                inspect(e);
                let mut other = bits.clone();
                for s in a {
                    s.coverage(vars, bits, external);
                }
                for s in b {
                    s.coverage(vars, &mut other, external);
                }
                bits.retain(|v, mask| {
                    if let Some(rhs) = other.get(v) {
                        *mask &= rhs;
                        true
                    } else {
                        false
                    }
                });
            }
        }
    }

    /// Does this process use a previous activation's output, either
    /// explicitly or on a path that leaves some bits unchanged?
    pub fn retains(&self, vars: &[VariableInfo]) -> bool {
        let mut bits = HashMap::default();
        let mut reads = Vec::new();
        self.coverage(vars, &mut bits, &mut reads);
        let mut retained = false;
        self.visit(&mut |_| {}, &mut |v| {
            retained |= reads.contains(&v)
                || !bits
                    .get(&v)
                    .is_some_and(|mask| mask.trailing_ones() >= vars[v].width as u64);
        });
        retained
    }

    pub fn visit(&self, read: &mut impl FnMut(usize), write: &mut impl FnMut(usize)) {
        self.accesses(
            &mut |input| {
                if let Input::Signal(i) = input {
                    read(i);
                }
            },
            write,
        );
    }

    pub fn accesses(&self, read: &mut impl FnMut(Input), write: &mut impl FnMut(usize)) {
        match self {
            Self::Assign(i, e) => {
                write(*i);
                e.inputs(read);
            }
            Self::Store(i, lsb, _, e) => {
                write(*i);
                lsb.inputs(read);
                e.inputs(read);
            }
            Self::For(spec) => {
                spec.start.inputs(read);
                spec.end.inputs(read);
                write(spec.counter);
                for stmt in &spec.body {
                    stmt.accesses(read, write);
                }
            }
            Self::Eval(e) => e.inputs(read),
            Self::Emit(_, args) => args.iter().for_each(|expr| expr.inputs(read)),
            Self::Break => {}
            Self::Blocking(stmt) | Self::Active(stmt) => stmt.accesses(read, write),
            Self::Block(stmts)
            | Self::Call(stmts)
            | Self::Parallel(stmts)
            | Self::OnChange(_, stmts, _) => {
                if let Self::OnChange(inputs, _, _) = self {
                    for &(i, _, _) in inputs {
                        read(Input::Signal(i));
                    }
                }
                for s in stmts {
                    s.accesses(read, write);
                }
            }
            Self::If(e, a, b) => {
                e.inputs(read);
                for stmt in a.iter().chain(b) {
                    stmt.accesses(read, write);
                }
            }
        }
    }
}

impl Plan {
    /// Disjoint static part assignments have a single value after all
    /// parts settle. Schedule their dependencies together. Overlaps still
    /// require net resolution or a multiple-driver diagnostic.
    fn collect_parts(&mut self) -> Option<()> {
        if !self
            .comb
            .iter()
            .any(|s| matches!(s, Stmt::Store(..) | Stmt::If(..) | Stmt::Block(..)))
        {
            return Some(());
        }
        let mut slots = HashMap::default();
        let mut result = Vec::with_capacity(self.comb.len());
        for stmt in self.comb.drain(..) {
            let Some((dest, bits)) = wiring::static_parts(&stmt, &self.variables) else {
                if let Stmt::Store(_, pos, _, _) = &stmt
                    && matches!(pos.op, Op::Const(..))
                {
                    return None;
                }
                result.push(stmt);
                continue;
            };
            let (slot, used) = slots.entry(dest).or_insert_with(|| {
                result.push(Stmt::Parallel(Vec::new()));
                (result.len() - 1, BigUint::default())
            });
            if &*used & &bits != BigUint::default() {
                return None;
            }
            *used |= bits;
            let Stmt::Parallel(parts) = &mut result[*slot] else {
                unreachable!()
            };
            parts.push(stmt);
        }
        self.comb = result;
        Some(())
    }

    /// Order combinational drivers once, with no recursive walk of a chain
    /// of nets. Leave cycles and competing drivers to the
    /// full scheduler, including its source diagnostics.
    pub fn schedule(mut self) -> Option<Self> {
        if !self.imports.is_empty() {
            return None;
        }
        // The resume slot also addresses loop back edges, child entries
        // and optional NBA flushes. Its size is independent of the PC.
        for process in &self.processes {
            let last = process.continuations().count() - 1 + process.loop_entries().count();
            u16::try_from(last).ok()?;
        }
        self.collect_parts()?;
        self.order(true)
    }

    fn order(mut self, resolve_wiring: bool) -> Option<Self> {
        let n = self.variables.len();
        let mut driver = vec![None; n];
        let mut block_reads = HashMap::default();
        let mut slices = HashMap::default();
        for (i, stmt) in self.comb.iter().enumerate() {
            if let Stmt::Assign(v, _) = stmt {
                if driver[*v].replace(i).is_some() {
                    return None;
                }
                continue;
            }
            let mut coverage = HashMap::default();
            let mut locals = crate::HashSet::default();
            stmt.locals(&mut |v| {
                locals.insert(v);
            });
            let mut reads = Vec::new();
            stmt.coverage(&self.variables, &mut coverage, &mut reads);
            reads.retain(|v| !locals.contains(v));
            block_reads.insert(i, reads);
            let mut conflict = false;
            let mut incomplete = None;
            stmt.visit(&mut |_| {}, &mut |v| {
                if locals.contains(&v) {
                    return;
                }
                conflict |= driver[v].replace(i).is_some_and(|previous| previous != i);
                if !matches!(stmt, Stmt::OnChange(..))
                    && !coverage
                        .get(&v)
                        .is_some_and(|mask| mask.trailing_ones() >= self.variables[v].width as u64)
                {
                    incomplete = Some(v);
                }
            });
            if conflict {
                return None;
            }
            if let Some(v) = incomplete {
                // output_slice requires all stores to target the same array.
                self.output_slice(stmt, v)?;
                slices.insert(v, coverage.remove(&v)?);
            }
        }
        if !slices.is_empty() && !self.covered_reads(&slices) {
            return None;
        }
        // The same process can be reached by its clock and by its
        // asynchronous reset. Require a unique writer on each, regardless
        // of the order in which the adapter listed them.
        let mut driven = writers::Writers::new(n);
        let mut reset_driven = writers::Writers::new(n);
        for (index, (event, body)) in self.ff.iter().enumerate() {
            let writers = if self.reset_clock_map.contains_key(event) {
                &mut reset_driven
            } else {
                &mut driven
            };
            writers.add(index, body, &driver, &self.variables)?;
        }
        if self
            .call_writes
            .iter()
            .any(|&v| driver[v].is_some() || driven.contains(v))
        {
            return None;
        }
        for p in &self.processes {
            for a in &p.actions {
                let mut conflict = false;
                // Startup writes complete before the first clock sample.
                // A register can therefore have an explicit initial value.
                let mut check = |v: usize| {
                    conflict |= driver[v].is_some()
                        || (p.kind != ProcessKind::Initializer && driven.contains(v))
                };
                match a {
                    Action::Assign(v, _) | Action::NewEvent(v) | Action::Nonblocking(v, ..) => {
                        check(*v)
                    }
                    Action::Sample(v, _) => {
                        if !matches!(&self.comb[driver[*v]?], Stmt::Assign(..)) {
                            return None;
                        }
                    }
                    Action::Execute(s) => s.visit(&mut |_| {}, &mut check),
                    _ => {}
                }
                if conflict {
                    return None;
                }
            }
        }
        let mut users = vec![Vec::new(); self.comb.len()];
        let mut degree = vec![0usize; self.comb.len()];
        let mut order = Vec::with_capacity(self.comb.len());
        for (i, stmt) in self.comb.iter().enumerate() {
            let mut read = |v: usize| {
                if let Some(d) = driver[v] {
                    // A level-sensitive procedure is disarmed while it
                    // runs. Reading its own target can use retained state.
                    if d == i && matches!(stmt, Stmt::OnChange(..)) {
                        return;
                    }
                    users[d].push(i);
                    degree[i] += 1;
                }
            };
            if let Some(reads) = block_reads.remove(&i) {
                reads.into_iter().for_each(read);
            } else {
                stmt.visit(&mut read, &mut |_| {});
            }
            if degree[i] == 0 {
                order.push(i);
            }
        }
        let mut cursor = 0;
        while let Some(&i) = order.get(cursor) {
            for &user in &users[i] {
                degree[user] -= 1;
                if degree[user] == 0 {
                    order.push(user);
                }
            }
            cursor += 1;
        }
        if order.len() != self.comb.len() {
            if resolve_wiring && self.resolve_wiring(&driver, &degree) {
                return self.order(false);
            }
            return None;
        }
        let mut stmts: Vec<_> = self.comb.into_iter().map(Some).collect();
        self.comb = order
            .into_iter()
            .map(|i| stmts[i].take().unwrap())
            .collect();
        self.declare_waited_inputs();
        Some(self)
    }
}

/// Result of lowering with an optional direct interpretation path. A
/// declined plan continues through normal lowering on the same analysis.
#[allow(clippy::large_enum_variant)]
pub enum Lowered<T> {
    Scheduled(T),
    Direct(Box<Plan>),
}

impl<T> Lowered<T> {
    pub fn scheduled(self) -> T {
        match self {
            Self::Scheduled(value) => value,
            Self::Direct(_) => unreachable!("direct interpretation disabled"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpretation {
    Disabled,
    Rtl,
    Timed,
}
