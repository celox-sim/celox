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
mod feedback;
pub use feedback::Feedback;
mod instance;
mod retention;
mod wiring;
mod writers;
pub use instance::Instance;

/// The initialization stream and each SV process use the same 32-bit LCG.
pub const URANDOM_MULTIPLIER: u32 = 1_664_525;
pub const URANDOM_INCREMENT: u32 = 1_013_904_223;

impl VariableInfo {
    /// Place a direct-plan slot in an anonymous scope. An empty component
    /// cannot be a source identifier. Preserve the storage path for state
    /// files and scheduler transfers without publishing it as a signal.
    pub fn hide_direct_path(&mut self) {
        if self.path.first().is_some_and(|part| !part.is_empty()) {
            self.path.insert(0, String::new());
        }
    }

    /// Restore the storage path when projecting a direct plan. Return
    /// whether this variable also belongs in the source lookup index.
    pub fn take_direct_visibility(&mut self) -> bool {
        if self.path.first().is_some_and(String::is_empty) {
            self.path.remove(0);
            false
        } else {
            !self.path.is_empty()
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct Plan {
    /// A synthetic parent for independent top modules has no user-visible name.
    pub hidden_root: bool,
    pub name: String,
    pub testbench_random_seed: Option<u64>,
    pub precision: TimePrecision,
    pub scale: TimeScale,
    pub variables: Vec<VariableInfo>,
    /// Variable index to bit positions of strings in a flat record.
    pub embedded_strings: HashMap<usize, Vec<usize>>,
    pub instances: Vec<Instance>,
    /// Only for designs using $dumpports. Root first, then instance order.
    /// Addresses are declaration indices local to each instance.
    pub evcd_ports: Vec<Vec<celox_design::EvcdPort<crate::SourceVarId>>>,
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
    /// Source and history registers initialized before the first time slot.
    pub initial_copies: Vec<(usize, usize)>,
    /// Virtual event domain handles `(handle, signal)` sensing `signal` at
    /// another edge or role without a combinational copy assignment.
    pub sensed_signals: Vec<(usize, usize)>,
    /// Single procedural assignments can look like net copies. Their
    /// outputs change only when the procedure actually executes.
    pub procedural_outputs: Vec<usize>,
    /// Variables driven by `always_comb`/`always_latch` (or two-state
    /// `always @*`) that must wait until time-zero `initial` and `always`
    /// procedures have started (IEEE 1800-2023 9.2.2.2, 9.2.2.3).
    pub after_initials: Vec<usize>,
    /// Storage controls for procedural overrides, indexed by the same
    /// declaration slots as ordinary writes, including through aliases.
    pub forces: Vec<ForceControl>,
    /// The frontend supplies the default value of undriven lanes
    /// (including Z for unconnected portions of an SV net).
    pub allow_undriven_parts: bool,
    pub comb: Vec<Stmt>,
    /// Independent observed lanes can require multiple settle passes.
    pub reactive_comb: bool,
    pub feedback: Vec<Feedback>,
    pub ff: Vec<(usize, Vec<Stmt>)>,
    pub reset_clock_map: HashMap<usize, usize>,
    pub sites: Vec<RuntimeEventSite>,
    pub extern_functions: Vec<celox_design::ExternFunction>,
    /// Lexical owners of reports emitted outside their declaring scope.
    pub report_homes: Vec<(usize, celox_design::SiteHome)>,
    pub processes: Vec<Process>,
    /// Automatic function slots saved per concurrent host initial block.
    pub testbench_locals: Vec<usize>,
    /// Automatic functions keyed by a local signal unique to the declaration.
    pub functions: HashMap<usize, Function>,
    /// Non-local destinations written by calls in timed processes, including
    /// the change counters updated by object property stores.
    pub call_writes: Vec<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct ForceControl {
    pub target: usize,
    pub enable: usize,
    pub value: usize,
    pub hold: Option<usize>,
    pub stored: bool,
    pub foreign: bool,
}

impl ForceControl {
    pub fn needs_activation(&self) -> bool {
        self.hold.is_some() && self.stored && !self.foreign
    }
}

#[derive(Clone, Debug)]
pub struct Function {
    pub locals: Vec<usize>,
    pub result: Option<usize>,
    pub body: Vec<FunctionStep>,
}

/// Control flow within a synchronous call. A return crosses all enclosing
/// loops, while break and continue belong to the innermost loop only.
#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
pub struct Frame {
    pub signed_random: Option<usize>,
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

#[derive(Clone, Debug)]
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
    pub arms_before_initial: bool,
    pub waits: Vec<Vec<(usize, celox_design::CounterKind)>>,
}

/// State which can outlive the current time slot. An entry number is
/// local to one process and neither encodes its kind nor its operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspensionKind {
    Timer,
    Join,
    Event(usize),
    Request(celox_design::ProcessOp, u32),
}

impl SuspensionKind {
    pub fn blocking(op: celox_design::ProcessOp) -> bool {
        use celox_design::ProcessOp::*;
        matches!(
            op,
            Await
                | Suspend
                | WaitEvent
                | WaitOrder
                | WaitTriggered
                | SemaphoreGet
                | MailboxPut
                | MailboxGet
                | MailboxPeek
        )
    }
}

impl Process {
    /// Origin of the implicit SystemVerilog process that supplies storage
    /// defaults before any user initializer can read a variable.
    pub const STORAGE_INITIALIZER: &'static str = "implicit storage initialization";

    /// Only a process that can still run after declaration initialization
    /// needs continuations at the first time-slot boundary. A static
    /// initializer must finish without suspending. Regular forks from it
    /// are illegal (IEEE 1800-2023 13.4.4). Independent observers, such as
    /// those of a covergroup, can outlive it and retain its kernel.
    pub fn can_resume_after_initialization(&self) -> bool {
        self.kind != celox_design::ProcessKind::Initializer
            || self
                .actions
                .iter()
                .any(|a| matches!(a, Action::Fork { unseeded: true, .. }))
    }

    /// Decode a synchronization operation at its issuing instruction.
    pub fn blocking_request(&self, word: u64) -> Option<(celox_design::ProcessOp, u32)> {
        use celox_design::{HostRequestKind, ProcessOp, host_request_site};
        let (kind, index) = HostRequestKind::decode(word)?;
        if kind != HostRequestKind::Process {
            return None;
        }
        let request = host_request_site(&self.frame.as_ref()?.requests, kind, index)?;
        let op = ProcessOp::from_code(request.operation & 0xff)?;
        // A watched call can return to this request when a disable
        // abandons the suspended callee.
        (SuspensionKind::blocking(op) || op == ProcessOp::WatchBlock).then_some((op, index))
    }

    // A fork reserves consecutive entries for its children, followed by
    // the parent. Other actions suspend at the following instruction.
    pub fn continuations(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(0).chain(self.actions.iter().enumerate().flat_map(|(pc, action)| {
            let entries = match action {
                Action::EnterCall(_) => 2,
                Action::LeaveCall => 1,
                Action::Fork { count, .. } => usize::from(*count) + 1,
                Action::Probe(..) | Action::Postponed(_) => 1,
                // SV reserves both staged and queued NBA entries.
                Action::Nonblocking(..) if self.sv_index.is_some() => 2,
                Action::Stop
                | Action::Yield
                | Action::PublishOutput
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
                | Action::Pending(_)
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
        // Several calls can jump back to the same body. Both execution
        // tiers resume by destination, keeping the first in source order.
        let mut seen = crate::HashSet::default();
        self.actions
            .iter()
            .enumerate()
            .filter_map(move |(pc, a)| match a {
                Action::Jump(target) if *target <= pc && seen.insert(*target) => Some(*target),
                _ => None,
            })
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    /// Skip the following display body during normal execution. The
    /// scheduler resumes at the body in the postponed region.
    Postponed(usize),
    EndPostponed,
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
    /// optional character index for byte updates on a string. The final
    /// field records synchronous drives in the Re-NBA region.
    Nonblocking(
        usize,
        Sample<usize>,
        usize,
        Expr,
        Sample<u64>,
        Option<Box<Expr>>,
        Option<celox_design::ClockingDrive>,
    ),
    Finish,
    Stop,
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
    /// Show an output write to event controls before continuing the caller.
    PublishOutput,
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
    /// The next action continues after the callee, and the following action
    /// starts argument evaluation. Both are distinct kernel continuations.
    EnterCall(Vec<celox_design::CallReference>),
    ReturnCall,
    LeaveCall,
    WaitFork,
    DisableFork,
    Wait(usize),
    /// Retest the predicate on process::resume, even if no new event arrives.
    LevelWait(usize),
    /// The predicate is still false after a wake. Re-arm the same wait
    /// without announcing another process status transition.
    Pending(usize),
    /// An immediate force-store changes storage without becoming another
    /// writer of the target (IEEE 1800-2023 10.6.2).
    ForceStore(Stmt),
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
#[derive(Clone, Debug)]
pub enum Request {
    Resource(Box<ResourceCall>),
    NonProgressingLoop,
    Settle,
    Written(usize),
    Start {
        name: String,
        clock: usize,
        limit: Option<Expr>,
        period: u64,
    },
    Next {
        clock: usize,
        cycles: celox_testbench::ClockCount<Expr>,
        period: u64,
    },
    Reset {
        signal: usize,
        clock: usize,
        cycles: celox_testbench::ClockCount<Expr>,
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
#[derive(Clone, Debug)]
pub struct ResourceCall {
    pub handle: String,
    pub method: ResourceMethod,
    pub ret: Option<celox_testbench::TestbenchTarget<usize, Expr>>,
}

#[derive(Clone, Debug)]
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
    RuntimeArg {
        name: Expr,
        default: Option<Expr>,
        string: bool,
    },
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Eval(Expr),
    Assign(usize, Expr),
    /// Destination, bit offset, write width and RHS.
    Store(usize, Expr, usize, Expr),
    Block(Vec<Stmt>),
    /// Private random stream shared by the procedure and its callees.
    /// Its state persists between activations, including reset edges.
    RandomStream {
        state: usize,
        /// The initial seed of $urandom. None selects the independent
        /// signed $random stream, whose initial value is zero.
        seed: Option<u32>,
        body: Vec<Stmt>,
    },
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
    /// A dynamic output argument commits at the edge without changing the
    /// calling function's current view of nonlocal variables.
    CopyOut(Box<Stmt>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    For(Box<ForLoop>),
    /// Runtime condition, body and step. A continue still runs the step.
    Loop {
        test: Box<LoopTest>,
        body: Vec<Stmt>,
        step: Vec<Stmt>,
        /// Induction variable and diagnostic site for a stalled counted loop.
        progress: Option<(usize, usize)>,
    },
    /// The prefix before the first possible disable can establish coverage.
    Named(u64, usize, Vec<Stmt>),
    Disable(u64),
    Break,
    Continue,
}

/// A loop with a signed 32-bit induction variable. A subtract
/// step starts at the upper bound and counts down to the lower bound.
#[derive(Clone, Debug)]
pub struct ForLoop {
    pub variable_name: String,
    pub clocked: bool,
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
    /// The packed array is evaluated once before inspecting its handles.
    ArrayBits(usize),
    Inside(Box<[StringPattern]>),
    FromHandle,
    FromBits,
    Concat,
    Call {
        code: u64,
        freeze: bool,
    },
}

/// A container operation bound to the element layout used by the heap.
/// Updates produce a new handle, which the issuing statement writes back.
#[derive(Clone, Copy, Debug)]
pub enum ContainerMethod {
    /// Evaluate and size-check a handle once, then unpack the elements.
    Fixed(u32),
    FixedSource,
    /// Evaluate a queue index containing `$` against the captured source.
    /// A detached key supplies the queue as a second operand.
    QueueIndex,
    Call(u64),
    Literal,
    Keyed {
        default: bool,
    },
    /// Convert a sequence handle, or capture a flat array once while
    /// the optional second operand builds a sequence from its elements.
    Convert,
    Element {
        /// A fixed-array row keeps its position when the array is replaced.
        /// A dynamic sequence element instead follows a captured cell.
        fixed_row: bool,
    },
    /// Capture a live element in an activation-owned heap cell.
    Capture,
    /// Read or forward an already captured element.
    Reference,
    /// Assign through an element reference, including after a suspension.
    StoreReference,
    Equal {
        case: bool,
    },
    Slice,
    Conditional,
    Update {
        opcode: u64,
        back: bool,
        pop: bool,
    },
    /// An integral associative key stored as a numerically ordered heap string.
    IntegralKey {
        signed: bool,
        wildcard: bool,
    },
    KeyBound {
        opcode: u64,
        key_width: usize,
    },
    Traverse {
        opcode: u64,
        signed: bool,
        /// Wildcard indices use the cursor's own width.
        key_width: Option<usize>,
    },
    Position {
        left: i128,
        right: i128,
    },
    Reduce {
        op: BinaryOp,
        empty_zero: bool,
        associative: bool,
        field: Option<Field>,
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
        component: u32,
        width: usize,
        four_state: bool,
    },
}

/// Streaming concatenations with a runtime length use the simulator heap.
/// A packed item consumes one operand, plus two bounds for a selected range.
#[derive(Clone, Debug)]
pub enum StreamItem {
    Bits,
    Append(u64),
    Range(u64),
}

#[derive(Clone, Debug)]
pub enum HeapStream {
    Pack {
        items: Vec<StreamItem>,
        finish: Vec<u64>,
    },
    Peek {
        width: usize,
        check: Option<u64>,
    },
    Take {
        opcode: u64,
        reserve: u64,
        free: bool,
    },
    TakeRange(u64),
}

#[derive(Clone, Copy, Debug)]
pub enum DpiValue {
    Scalar(celox_sir::extern_abi::ExternValue),
    String,
}

#[derive(Clone, Debug)]
pub enum ObjectMethod {
    /// Evaluate actuals in source order, then call the linked C entry
    /// with integer words in formal order.
    Extern {
        function: u32,
        actuals: Vec<(usize, DpiValue)>,
        result: Option<DpiValue>,
    },
    Stream(HeapStream),
    Coverage(Coverage),
    Heap(u64),
    Register(u32, celox_heap::randomization::Registered),
    StaticBlocks(u32, Vec<(u32, u32)>),
    /// The first operands are the writable variables in field order.
    /// The remaining operands supply the constraint inputs.
    ScopeSolve(celox_heap::randomization::Program),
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
    /// $random or $dist_uniform. The first operand, when supplied, is
    /// the seed variable. A pair of bounds selects $dist_uniform.
    Uniform,
    Random {
        range: bool,
    },
    /// Plain arguments are destinations. For an enum the first argument
    /// is the destination and the remaining arguments are its members.
    Randomize {
        enumeration: bool,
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
    /// Destinations in the same order as the actual expressions at this call.
    pub parameters: Vec<usize>,
    /// Bind each reference to the caller's storage at entry. The owner of
    /// a property is captured once, while its contents stay live.
    pub references: Vec<(usize, Expr)>,
    pub arguments: Vec<Expr>,
    /// Destination and value conversion for each output or inout formal.
    pub outputs: Vec<(usize, Expr)>,
    /// Free variables and time read by the function, including nested calls.
    /// These participate in sensitivity and are never evaluated as arguments.
    pub dependencies: Vec<Expr>,
}

impl Invocation {
    pub fn inputs(&self) -> impl Iterator<Item = &Expr> {
        self.arguments
            .iter()
            .chain(self.references.iter().map(|(_, place)| place))
            .chain(&self.dependencies)
    }
}

/// A range in a streaming concatenation, in most significant first order.
/// Missing elements contribute the default value of their storage type.
#[derive(Clone, Debug)]
pub struct StreamPart {
    pub source: Option<(usize, usize)>,
    pub width: usize,
    pub two_state: bool,
}

/// A fixed array supplies an element expression indexed by the current
/// position. A heap array supplies one snapshot handle for the whole walk.
#[derive(Clone, Copy, Debug)]
pub enum ArraySource {
    Fixed {
        left: i128,
        right: i128,
    },
    Container {
        layout: u64,
        associative: bool,
        encoded_key: Option<(usize, bool, bool)>,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum ArrayKey {
    Integral,
    Real,
    String,
}

#[derive(Clone, Copy, Debug)]
pub enum Selection {
    Find { first: bool, backward: bool },
    Extremum { key: ArrayKey, minimum: bool },
    Unique(ArrayKey),
}

#[derive(Clone, Debug)]
pub enum ArrayMethod {
    Reduce {
        op: BinaryOp,
        empty_zero: bool,
    },
    Locate {
        selection: Selection,
        queue: u64,
        result: Expr,
    },
}

#[derive(Clone, Debug)]
pub struct ArrayCall {
    pub source: ArraySource,
    pub method: ArrayMethod,
    pub array: Expr,
    pub projection: Expr,
    pub item: usize,
    pub position: usize,
    pub index: usize,
    /// Row selectors are evaluated once before reading the array.
    pub captures: Vec<(usize, Expr)>,
}

impl ArrayCall {
    pub fn locals(&self) -> impl Iterator<Item = usize> + '_ {
        [self.item, self.position]
            .into_iter()
            .chain((self.index != self.position).then_some(self.index))
            .chain(self.captures.iter().map(|(i, _)| *i))
    }

    pub fn expressions(&self) -> impl Iterator<Item = &Expr> {
        self.captures
            .iter()
            .map(|(_, expr)| expr)
            .chain([&self.array, &self.projection])
            .chain(match &self.method {
                ArrayMethod::Locate { result, .. } => Some(result),
                ArrayMethod::Reduce { .. } => None,
            })
    }
}

/// Memory input for a fixed array. The reader reports errors
/// after returning the valid prefix, which must still update the destination.
#[derive(Clone, Debug)]
pub struct FixedLoad {
    pub descriptor: celox_design::MemoryFileLoad,
    pub text: Option<String>,
    pub reports: [usize; 2],
}

/// A read can report a short file or a malformed word after a valid prefix.
pub fn memory_reports(
    sites: &mut Vec<RuntimeEventSite>,
    scope: &str,
    location: Option<celox_design::ReportLocation>,
) -> [usize; 2] {
    [
        celox_design::Severity::Warning,
        celox_design::Severity::Error,
    ]
    .map(|severity| {
        let id = sites.len();
        sites.push(RuntimeEventSite {
            kind: celox_design::RuntimeEventKind::Report(severity),
            template: Some("%s".into()),
            sizing: celox_design::DisplaySizing::Ieee,
            scope: Some(scope.to_owned()),
            location: location.clone(),
            assertion: None,
            deferred: None,
            timestamp_arg: false,
            time_format_arg: false,
            arg_float_precision: vec![None],
            arg_is_handle: vec![true],
            arg_widths: vec![32],
            arg_signed: vec![false],
            arg_is_string: vec![false],
            home: None,
        });
        id
    })
}

/// Memory input for a queue, dynamic array or integral-indexed associative array.
#[derive(Clone, Debug)]
pub struct SequenceLoad {
    pub descriptor: Vec<u8>,
    pub source: String,
    pub inline: bool,
    pub layout: u64,
    pub four_state: bool,
    pub reports: [usize; 2],
}

#[derive(Clone, Debug)]
pub enum Op {
    Array(Box<ArrayCall>),
    /// Raise a diagnostic only if this branch is evaluated.
    Error(&'static str),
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
    /// Guard an access before evaluating its value. The site describes
    /// the fatal report for a failed check, even inside a nested call.
    Checked(usize, Box<Expr>, Box<Expr>),
    Const(BigUint, BigUint),
    /// Intern the bytes in the running simulator's heap.
    String(Vec<u8>),
    StringMethod(StringMethod, Vec<Expr>),
    /// Pack a validated $timeformat update. True denotes a string suffix,
    /// false a packed integral suffix with leading zero padding.
    TimeFormat(bool, Vec<Expr>),
    ReadSequence(Box<SequenceLoad>, Vec<Expr>),
    /// Fixed memory load and the current array, start and finish.
    ReadMemory(Box<FixedLoad>, Vec<Expr>),
    /// Each wire driver starts at a bit offset and supplies a separate
    /// strength for zero and one. Resolve only the lanes it covers.
    Resolve(Vec<(usize, u8, u8)>, Vec<Expr>),
    StringCompare(BinaryOp, Box<Expr>, Box<Expr>),
    /// Rounded unsigned time in the calling scope. Operand is ticks per unit.
    Time(u64),
    /// For a resize (Ident), the result's signedness controls extension.
    Unary(UnaryOp, Box<Expr>),
    /// A positive rounded real repeat count can exceed a machine word.
    RealCount(Box<Expr>),
    /// A flattened index can repeat a call in its address and its
    /// bounds checks. None opens a fresh evaluation, Some identifies
    /// one syntactic call. Untaken arms never evaluate their calls.
    Index(Option<usize>, Box<Expr>),
    /// Store offset guarded by a fixed window. The guard proves that
    /// the entire write fits inside these lanes, even for a dynamic index.
    Window(Box<Expr>, usize, usize),
    /// Flat position, element stride in bits and constant lane within
    /// every possible element of a dynamically indexed array.
    ElementOffset(Box<Expr>, usize, usize),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Power(Box<Expr>, Box<Expr>),
    Mux(Box<Expr>, Box<Expr>, Box<Expr>),
    /// A conditional of opaque values or arrays, with element-wise
    /// defaults under an ambiguous predicate (IEEE 1800-2023 11.4.11).
    ElementMux(
        celox_design::ConditionalLayout,
        Box<Expr>,
        Box<Expr>,
        Box<Expr>,
    ),
    Select(Box<Expr>, usize),
    Slice(Box<Expr>, Box<Expr>),
    /// Count bits matching any control. Evaluate the data and controls
    /// once each, even when a control repeats or calls a function.
    CountBits(Vec<Expr>),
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
    /// Conservative (first bit, length) for ownership checks. Only an
    /// unconditional constant store establishes definite assignment.
    fn store_range(&self, width: usize) -> Option<(usize, usize)> {
        match &self.op {
            Op::Const(start, mask) if mask.bits() == 0 => {
                Some((usize::try_from(start).ok()?, width))
            }
            Op::Window(_, start, len) => Some((*start, *len)),
            _ => None,
        }
    }

    /// A fixed row store replaces its receiver's handle, including the
    /// enclosing handles when the selected row is itself nested.
    fn row_destination(&self) -> Option<usize> {
        let Op::Container(
            ContainerMethod::Update {
                opcode: celox_heap::containers::SET,
                pop: false,
                back: false,
            },
            _,
            args,
        ) = &self.op
        else {
            return None;
        };
        if !matches!(args.get(1)?.op, Op::Const(..)) {
            return None;
        }
        let mut receiver = args.first()?;
        while let Op::Container(ContainerMethod::Element { fixed_row: true }, _, parts) =
            &receiver.op
        {
            receiver = parts.first()?;
        }
        match receiver.op {
            Op::Read(slot) => Some(slot),
            _ => None,
        }
    }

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
    pub fn input_ranges(&self, f: &mut dyn FnMut(Input, Option<(usize, usize)>)) {
        match &self.op {
            Op::Read(i) => f(Input::Signal(*i), None),
            Op::Time(_) => f(Input::Time, None),
            Op::Error(_) | Op::String(..) | Op::Const(..) => {}
            Op::Select(a, start) => {
                if let Op::Read(i) = a.op {
                    f(Input::Signal(i), Some((*start, self.width)));
                } else {
                    a.input_ranges(f);
                }
            }
            Op::Unary(_, a)
            | Op::Index(_, a)
            | Op::ElementOffset(a, ..)
            | Op::Window(a, ..)
            | Op::RealCount(a) => a.input_ranges(f),
            Op::Binary(_, a, b)
            | Op::Checked(_, a, b)
            | Op::StringCompare(_, a, b)
            | Op::Power(a, b)
            | Op::Slice(a, b) => {
                a.input_ranges(f);
                b.input_ranges(f);
            }
            Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
                c.input_ranges(f);
                a.input_ranges(f);
                b.input_ranges(f);
            }
            Op::Array(call) => {
                for expr in call.expressions() {
                    expr.input_ranges(&mut |input, range| {
                        if !matches!(input, Input::Signal(i) if call.locals().any(|slot| slot == i))
                        {
                            f(input, range);
                        }
                    });
                }
            }
            Op::Invoke(call) => call.inputs().for_each(|e| e.input_ranges(f)),
            Op::Channel {
                endpoints: parts, ..
            }
            | Op::Gather(_, parts)
            | Op::Lookup(parts)
            | Op::Object(_, parts)
            | Op::Container(_, _, parts)
            | Op::Resolve(_, parts)
            | Op::TimeFormat(_, parts)
            | Op::ReadSequence(_, parts)
            | Op::ReadMemory(_, parts)
            | Op::StringMethod(_, parts)
            | Op::CountBits(parts)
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
            Self::If(_, a, b)
            | Self::Loop {
                body: a, step: b, ..
            } => {
                for stmt in a.iter().chain(b) {
                    stmt.locals(local);
                }
            }
            Self::Named(_, _, body)
            | Self::RandomStream { body, .. }
            | Self::Block(body)
            | Self::Call(body) => {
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
            Self::If(_, a, b)
            | Self::Loop {
                body: a, step: b, ..
            } => a.iter().chain(b).any(Self::commits_in_active),
            Self::For(spec) => spec.body.iter().any(Self::commits_in_active),
            Self::Named(_, _, body)
            | Self::RandomStream { body, .. }
            | Self::Block(body)
            | Self::Call(body)
            | Self::Parallel(body) => body.iter().any(Self::commits_in_active),
            _ => false,
        }
    }

    /// May sampling this clock halt the simulation (`$finish`, `$stop`, `$fatal`)?
    pub fn may_halt(&self, sites: &[celox_design::RuntimeEventSite]) -> bool {
        match self {
            Self::Emit(site, _) => sites.get(*site).is_some_and(|site| {
                matches!(
                    site.kind,
                    celox_design::RuntimeEventKind::Finish | celox_design::RuntimeEventKind::Stop
                ) || site.kind.is_fatal()
            }),
            Self::Active(inner) | Self::Blocking(inner) | Self::CopyOut(inner) => {
                inner.may_halt(sites)
            }
            Self::If(_, a, b)
            | Self::Loop {
                body: a, step: b, ..
            } => a.iter().chain(b).any(|stmt| stmt.may_halt(sites)),
            Self::For(spec) => spec.body.iter().any(|stmt| stmt.may_halt(sites)),
            Self::OnChange(_, body, _)
            | Self::Named(_, _, body)
            | Self::RandomStream { body, .. }
            | Self::Block(body)
            | Self::Call(body)
            | Self::Parallel(body) => body.iter().any(|stmt| stmt.may_halt(sites)),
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
            Self::Continue | Self::Disable(_) | Self::Break => {}
            Self::Named(_, prefix, body) => {
                for s in &body[..*prefix] {
                    s.coverage(vars, bits, external);
                }
                // A disable can bypass every store in the suffix.
                // Still account for reads after local initialization.
                let mut conditional = bits.clone();
                for s in &body[*prefix..] {
                    s.coverage(vars, &mut conditional, external);
                }
            }
            Self::Blocking(stmt) | Self::Active(stmt) | Self::CopyOut(stmt) => {
                stmt.coverage(vars, bits, external)
            }
            // The body may not run. Its inputs and event expression
            // determine evaluation order, but no store is unconditional.
            Self::Loop { .. } | Self::OnChange(..) => {
                self.visit(&mut |i| read(i, None), &mut |_| {})
            }
            Self::RandomStream { body: stmts, .. }
            | Self::Block(stmts)
            | Self::Call(stmts)
            | Self::Parallel(stmts) => {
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
                retention::intersect(bits, &other);
            }
        }
    }

    /// A group of simultaneous continuous assignments can wake itself
    /// through a neighbouring lane. A procedural body is disarmed while
    /// running and consumes changes from its own writes on completion.
    pub fn disarms_during_execution(&self) -> bool {
        matches!(self, Self::OnChange(_, body, slots) if slots.is_some() || !matches!(body.as_slice(), [Self::Parallel(_)]))
    }

    /// A partially driven variable can have untouched lanes, but each
    /// lane written on any path must be defined on every path. An indexed
    /// write without a static bound cannot establish that property.
    fn covered_stores(&self, dest: usize, mask: &BigUint) -> bool {
        let covers = |s: &Self| s.covered_stores(dest, mask);
        match self {
            Self::Store(i, offset, width, _) if *i == dest => offset
                .store_range(*width)
                .is_some_and(|(lsb, len)| (mask >> lsb).trailing_ones() >= len as u64),
            Self::Assign(i, _) => *i != dest,
            Self::Store(..) | Self::Eval(_) | Self::Emit(..) => true,
            Self::If(_, yes, no) => yes.iter().chain(no).all(covers),
            // A covered procedure may also absorb a continuous part.
            // Only effect-free private updates may travel with it.
            Self::Blocking(local) => instance::pure_sample_count(local).is_some() && covers(local),
            Self::Block(body) | Self::Parallel(body) => body.iter().all(covers),
            _ => false,
        }
    }

    /// Does this process use a previous activation's output, either
    /// explicitly or on a path that leaves some bits unchanged?
    pub fn retains(&self, vars: &[VariableInfo]) -> bool {
        let mut bits = HashMap::default();
        let mut reads = Vec::new();
        self.coverage(vars, &mut bits, &mut reads);
        let mut retained = false;
        let mut locals = crate::HashSet::default();
        self.locals(&mut |v| {
            locals.insert(v);
        });
        self.visit(&mut |_| {}, &mut |v| {
            if locals.contains(&v) {
                return;
            }
            retained |= reads.contains(&v)
                || !bits.get(&v).is_some_and(|mask| {
                    mask.trailing_ones() >= vars[v].width as u64 || self.covered_stores(v, mask)
                });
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
        self.access_ranges(read, &mut |i, _| write(i));
    }

    fn access_ranges(
        &self,
        read: &mut impl FnMut(Input),
        write: &mut impl FnMut(usize, Option<(&Expr, usize)>),
    ) {
        self.walk_accesses(read, write, &mut |_| {});
    }

    fn walk_accesses(
        &self,
        read: &mut impl FnMut(Input),
        write: &mut impl FnMut(usize, Option<(&Expr, usize)>),
        eval: &mut impl FnMut(&Expr),
    ) {
        match self {
            Self::Assign(i, e) => {
                write(*i, None);
                e.inputs(read);
            }
            Self::Store(i, lsb, width, e) => {
                write(*i, Some((lsb, *width)));
                lsb.inputs(read);
                e.inputs(read);
            }
            Self::For(spec) => {
                spec.start.inputs(read);
                spec.end.inputs(read);
                write(spec.counter, None);
                for stmt in &spec.body {
                    stmt.walk_accesses(read, write, eval);
                }
            }
            Self::Eval(e) => {
                eval(e);
                e.inputs(read);
            }
            Self::Emit(_, args) => args.iter().for_each(|expr| expr.inputs(read)),
            Self::Continue | Self::Disable(_) | Self::Break => {}
            Self::Loop {
                test, body, step, ..
            } => {
                match test.as_ref() {
                    LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                        e.inputs(read)
                    }
                    LoopTest::Always => {}
                }
                for s in body.iter().chain(step) {
                    s.walk_accesses(read, write, eval);
                }
            }
            Self::Blocking(stmt) | Self::Active(stmt) | Self::CopyOut(stmt) => {
                stmt.walk_accesses(read, write, eval)
            }
            Self::RandomStream { state, body, .. } => {
                write(*state, None);
                for s in body {
                    s.walk_accesses(read, write, eval);
                }
            }
            Self::Named(_, _, stmts)
            | Self::Block(stmts)
            | Self::Call(stmts)
            | Self::Parallel(stmts)
            | Self::OnChange(_, stmts, _) => {
                if let Self::OnChange(inputs, _, _) = self {
                    for &(i, _, _) in inputs {
                        read(Input::Signal(i));
                    }
                }
                for s in stmts {
                    s.walk_accesses(read, write, eval);
                }
            }
            Self::If(e, a, b) => {
                e.inputs(read);
                for stmt in a.iter().chain(b) {
                    stmt.walk_accesses(read, write, eval);
                }
            }
        }
    }
}

impl Plan {
    /// Disjoint static part assignments have a single value after all
    /// parts settle. Schedule their dependencies together. Overlaps still
    /// require net resolution or a multiple-driver diagnostic.
    fn collect_parts(&mut self, observed: bool) -> Option<()> {
        if !self.comb.iter().any(|s| {
            matches!(
                s,
                Stmt::Store(..) | Stmt::If(..) | Stmt::Block(..) | Stmt::Call(..)
            )
        }) {
            return Some(());
        }
        let mut slots = HashMap::default();
        // The prefix holds the drivers retained so far. Empty Parallel
        // placeholders fill the gap between it and the unread suffix, so
        // a new group can use the first gap without moving the suffix.
        let result = &mut self.comb;
        let mut kept = 0;
        for index in 0..result.len() {
            let stmt = &result[index];
            // An inlined function can drive one element of an array. Its
            // automatic temporaries have to execute before that store.
            let part = if let Stmt::Call(body) = stmt
                && let Some((store @ Stmt::Store(dest, ..), locals)) = body.split_last()
                && locals.iter().all(|s| matches!(s, Stmt::Blocking(_)))
            {
                let mut feedback = false;
                stmt.visit(&mut |v| feedback |= v == *dest, &mut |_| {});
                if feedback {
                    None
                } else {
                    wiring::static_parts(store, &self.variables)
                }
            } else {
                wiring::static_parts(stmt, &self.variables)
            };
            let Some((dest, bits)) = part else {
                if let Stmt::Store(_, pos, _, _) = stmt
                    && matches!(pos.op, Op::Const(..))
                {
                    return None;
                }
                if kept != index {
                    result.swap(kept, index);
                }
                kept += 1;
                continue;
            };
            let stmt = std::mem::replace(&mut result[index], Stmt::Parallel(Vec::new()));
            let (slot, used) = slots.entry(dest).or_insert_with(|| {
                let slot = kept;
                kept += 1;
                (slot, BigUint::default())
            });
            if &*used & &bits != BigUint::default() {
                return None;
            }
            *used |= bits;
            if matches!(stmt, Stmt::Call(_))
                && let Stmt::Parallel(parts) = &mut result[*slot]
            {
                result[*slot] = Stmt::Block(std::mem::take(parts));
            }
            let (Stmt::Parallel(parts) | Stmt::Block(parts)) = &mut result[*slot] else {
                unreachable!()
            };
            // Keep array output connections visible to output_slice,
            // including ports that already group several element stores.
            if let Stmt::Parallel(stores) = stmt {
                parts.extend(stores);
            } else {
                parts.push(stmt);
            }
        }
        result.truncate(kept);
        // A procedure can also drive other outputs after reading a
        // neighbouring lane. Place disjoint continuous parts before it
        // so coverage and the normal dependency check see those writes.
        if slots.is_empty() {
            return Some(());
        }
        let mut consumed = crate::HashSet::default();
        for i in 0..result.len() {
            if observed && matches!(result[i], Stmt::OnChange(..)) {
                continue;
            }
            if !matches!(result[i], Stmt::Block(_) | Stmt::OnChange(_, _, Some(_))) {
                continue;
            }
            let mut shared = crate::HashSet::default();
            result[i].visit(&mut |_| {}, &mut |v| {
                if slots.get(&v).is_some_and(|(slot, _)| *slot != i) {
                    shared.insert(v);
                }
            });
            if shared.is_empty() {
                continue;
            }
            // Reading another driver's lanes can look like feedback at
            // module scope. Discard an inferred observer only when the
            // combined block proves it retains no state.
            let inferred = if let Stmt::OnChange(_, body, Some(_)) = &mut result[i] {
                let [Stmt::Block(inner)] = body.as_mut_slice() else {
                    return None;
                };
                result[i] = Stmt::Block(std::mem::take(inner));
                true
            } else {
                false
            };
            for v in shared {
                let (slot, used) = &slots[&v];
                let available = ((BigUint::from(1u8) << self.variables[v].width) - 1u8) ^ used;
                if !result[i].covered_stores(v, &available) || !consumed.insert(*slot) {
                    return None;
                }
                let parts = std::mem::replace(&mut result[*slot], Stmt::Parallel(Vec::new()));
                let Stmt::Block(body) = &mut result[i] else {
                    unreachable!()
                };
                body.insert(0, parts);
            }
            if inferred && result[i].retains(&self.variables) {
                return None;
            }
        }
        if !consumed.is_empty() {
            let mut indices = 0..result.len();
            result.retain(|_| !consumed.contains(&indices.next().unwrap()));
        }
        Some(())
    }

    /// Order combinational drivers once, with no recursive walk of a chain
    /// of nets.
    pub fn schedule(self) -> Option<Self> {
        self.try_schedule().ok()
    }

    pub fn try_schedule(self) -> Result<Self, String> {
        self.try_schedule_with_swaps(|_, _| {})
    }

    /// Keep consumer-owned metadata aligned with the processes reordered
    /// by scheduling. Each swap is reported in the order it is performed.
    pub fn try_schedule_with_swaps(
        self,
        mut swapped: impl FnMut(usize, usize),
    ) -> Result<Self, String> {
        self.schedule_comb(false, &mut swapped)
    }

    /// Veryl's analyzer validates disjoint writers at bit granularity.
    /// An observable procedure can both start and finish a path through
    /// other lanes of the same signal. Such a path has no single block order.
    pub fn schedule_observed(self) -> Option<Self> {
        self.try_schedule_observed().ok()
    }

    pub fn try_schedule_observed(self) -> Result<Self, String> {
        let observed = !self.sites.is_empty()
            && self.processes.is_empty()
            && self.comb.iter().any(|s| matches!(s, Stmt::OnChange(..)));
        self.schedule_comb(observed, &mut |_, _| {})
    }

    fn schedule_comb(
        mut self,
        observed: bool,
        swapped: &mut dyn FnMut(usize, usize),
    ) -> Result<Self, String> {
        if let Some((_, package, name)) = self.imports.first() {
            return Err(format!("unresolved package reference `{package}::{name}`"));
        }
        // The resume slot also addresses loop back edges, child entries
        // and optional NBA flushes. Its size is independent of the PC.
        for process in &self.processes {
            let last = process.continuations().count() - 1 + process.loop_entries().count();
            u32::try_from(last).map_err(|_| {
                format!(
                    "{} needs {last} continuation slots, exceeding the 32-bit process limit",
                    process.origin
                )
            })?;
        }
        self.collect_parts(observed).ok_or_else(|| {
            format!(
                "overlapping or incomplete partial drivers in `{}`",
                self.name
            )
        })?;
        // A statement with observable effects can run on an intermediate
        // value of a chain of continuous assignments. Keep those delta cycles.
        if let Err(reason) = self.order(!observed, &HashMap::default()) {
            if !observed {
                return Err(reason);
            }
            self.reactive_comb = true;
            for stmt in &mut self.comb {
                if !matches!(stmt, Stmt::OnChange(..)) {
                    let mut terms = Vec::new();
                    stmt.visit(
                        &mut |i| terms.push((i, 0, self.variables[i].width)),
                        &mut |_| {},
                    );
                    terms.sort_unstable();
                    terms.dedup();
                    let body = std::mem::replace(stmt, Stmt::Block(Vec::new()));
                    *stmt = Stmt::OnChange(terms, vec![body], None);
                }
            }
        }
        self.declare_waited_inputs(swapped);
        Ok(self)
    }

    fn order(
        &mut self,
        resolve_wiring: bool,
        ordered_parts: &HashMap<usize, usize>,
    ) -> Result<(), String> {
        // Prefix rewrites order independent continuous drivers by their
        // lane dependencies. Keep their original coverage rules on the
        // second pass without relaxing checks on authored procedures.
        let parts = |i: usize| match &self.comb[i] {
            Stmt::Parallel(body) => Some(body),
            Stmt::Block(body) if ordered_parts.contains_key(&i) => Some(body),
            _ => None,
        };
        let name = |slot: usize| self.variables[slot].path.join(".");
        let n = self.variables.len();
        let mut driver = vec![None; n];
        // Independent row stores can share a heap handle. The frontend
        // checks ownership per row, so these are ordering dependencies
        // only, not competing assignments to the whole handle.
        let mut row_drivers: HashMap<usize, Vec<usize>> = HashMap::default();
        let mut shared = Vec::new();
        let mut block_reads = HashMap::default();
        let mut slices = HashMap::default();
        for (i, stmt) in self.comb.iter().enumerate() {
            if let Stmt::Assign(v, _) = stmt {
                if driver[*v].replace(i).is_some() {
                    return Err(format!("multiple combinational drivers for `{}`", name(*v)));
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
            // resolve_wiring proved every read of this destination
            // sees a preceding store or an independently driven lane.
            if let Some(dest) = ordered_parts.get(&i) {
                reads.retain(|v| v != dest);
            }
            reads.retain(|v| !locals.contains(v));
            let mut conflict = None;
            let mut incomplete = None;
            let mut write = |v: usize, _: Option<(&Expr, usize)>| {
                if locals.contains(&v) {
                    return;
                }
                if let Some(previous) = driver[v].replace(i)
                    && previous != i
                {
                    if resolve_wiring
                        && matches!(stmt, Stmt::Block(_))
                        && matches!(self.comb[previous], Stmt::Block(_))
                    {
                        shared.push((previous, i, v));
                    } else {
                        conflict = Some(v);
                    }
                }
                if !matches!(stmt, Stmt::OnChange(..))
                    && !coverage.get(&v).is_some_and(|mask| {
                        mask.trailing_ones() >= self.variables[v].width as u64
                            || (self.allow_undriven_parts && parts(i).is_some()
                                || self.procedural_outputs.contains(&v))
                                && stmt.covered_stores(v, mask)
                    })
                {
                    incomplete = Some(v);
                }
            };
            stmt.walk_accesses(&mut |_| {}, &mut write, &mut |expr| {
                if let Some(v) = expr.row_destination()
                    && !locals.contains(&v)
                {
                    // The receiver is read to preserve the other rows.
                    // Remove that occurrence only. An explicit read of
                    // the array on the RHS still needs its other drivers.
                    if let Some(pos) = reads.iter().position(|&r| r == v) {
                        reads.swap_remove(pos);
                    }
                    let rows = row_drivers.entry(v).or_default();
                    if rows.last() != Some(&i) {
                        rows.push(i);
                    }
                }
            });
            block_reads.insert(i, reads);
            if let Some(v) = conflict {
                return Err(format!("conflicting combinational writes to `{}`", name(v)));
            }
            if let Some(v) = incomplete {
                // output_slice requires all stores to target the same array.
                let bits = self
                    .output_slice(stmt, v)
                    .and_then(|()| coverage.remove(&v))
                    .ok_or_else(|| {
                        format!("incomplete combinational assignment to `{}`", name(v))
                    })?;
                slices.insert(v, bits);
            }
        }
        if !shared.is_empty() {
            if let Err(v) = self.join_partial_blocks(&shared) {
                return Err(format!(
                    "conflicting combinational writes to `{}`",
                    self.variables[v].path.join(".")
                ));
            }
            // Each group of shared blocks now has one driver. Rebuild the
            // read sets and the driver indices for the smaller graph.
            return self.order(resolve_wiring, ordered_parts);
        }
        if !slices.is_empty() && !self.covered_reads(&slices) {
            return Err(format!(
                "read of an undriven array slice in `{}`",
                self.name
            ));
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
            writers
                .add(index, body, &driver, &self.comb, &self.variables)
                .ok_or_else(|| {
                    format!(
                        "clocked process {} on `{}` has overlapping writers",
                        index + 1,
                        name(*event)
                    )
                })?;
        }
        if self
            .call_writes
            .iter()
            .any(|&v| driver[v].is_some() || driven.contains(v))
        {
            return Err(format!(
                "a function writes an already driven signal in `{}`",
                self.name
            ));
        }
        for (index, p) in self.processes.iter_mut().enumerate() {
            // An implicit allocation is needed even when a port will
            // drive the variable at time zero. It contributes no driver.
            if p.sv_index.is_some()
                && p.kind == ProcessKind::Initializer
                && p.origin.construct == Process::STORAGE_INITIALIZER
            {
                continue;
            }
            if p.sv_index.is_some() && p.origin.construct == "always_ff" {
                for action in &p.actions {
                    driven
                        .action(
                            self.ff.len() + index,
                            action,
                            &driver,
                            &self.comb,
                            &self.variables,
                        )
                        .ok_or_else(|| format!("multiple variable drivers in {}", p.origin))?;
                }
                continue;
            }
            let mut startup = !p.repeats && p.kind == ProcessKind::Regular;
            for a in &mut p.actions {
                // SV one-shot initial blocks can deposit values even
                // after suspension. They are not repeating edge drivers.
                startup &=
                    p.sv_index.is_some() || matches!(a, Action::Assign(..) | Action::Execute(_));
                let mut conflict = false;
                // Startup writes complete before the first clock sample.
                // A register can therefore have an explicit initial value.
                let mut check = |v: usize| {
                    let initializer = p.kind == ProcessKind::Initializer;
                    conflict |= driver[v].is_some_and(|d| {
                        // A declaration initializer precedes the first
                        // activation of a procedural combinational writer.
                        !(initializer
                            && (matches!(self.comb[d], Stmt::OnChange(..))
                                || self.procedural_outputs.contains(&v)))
                        // A host callable runs between clock edges. It can deposit
                        // a register value without introducing a second clock driver.
                    }) || (!initializer
                        && !startup
                        && p.kind != ProcessKind::Callable
                        && driven.contains(v))
                };
                match &*a {
                    Action::Assign(v, _) | Action::NewEvent(v) | Action::Nonblocking(v, ..) => {
                        check(*v)
                    }
                    Action::Sample(v, _) => {
                        if !matches!(driver[*v].map(|d| &self.comb[d]), Some(Stmt::Assign(..))) {
                            return Err(format!(
                                "event sample `{}` needs a continuous driver",
                                name(*v)
                            ));
                        }
                    }
                    Action::Execute(s) => s.visit(&mut |_| {}, &mut |v| {
                        if self.allow_undriven_parts
                            && let Some(i) = driver[v]
                            && let Some(parts) = parts(i)
                        {
                            let mut used = HashMap::default();
                            self.comb[i].coverage(&self.variables, &mut used, &mut Vec::new());
                            if !parts.is_empty()
                                && let Some(mask) = used.get(&v)
                            {
                                let available =
                                    ((BigUint::from(1u8) << self.variables[v].width) - 1u8) ^ mask;
                                if s.covered_stores(v, &available) {
                                    return;
                                }
                            }
                        }
                        check(v)
                    }),
                    _ => {}
                }
                // A virtual clocking drive dispatches to the interface
                // captured at the point of issue. A different instance
                // can be driven from a port. Diagnose a conflict only
                // when the process actually selects that destination.
                if conflict
                    && let Action::Nonblocking(
                        _,
                        _,
                        _,
                        value,
                        _,
                        _,
                        Some(celox_design::ClockingDrive::Virtual),
                    ) = a
                {
                    value.op =
                        Op::Error("clocking drive selects a signal driven by another process");
                    continue;
                }
                if conflict {
                    return Err(format!(
                        "{} writes a signal driven by another process",
                        p.origin
                    ));
                }
            }
        }
        let mut users = vec![Vec::new(); self.comb.len()];
        let mut degree = vec![0usize; self.comb.len()];
        let mut order = Vec::with_capacity(self.comb.len());
        for (i, stmt) in self.comb.iter().enumerate() {
            let mut read = |v: usize| {
                if let Some(rows) = row_drivers.get(&v) {
                    for &d in rows {
                        if d != i {
                            users[d].push(i);
                            degree[i] += 1;
                        }
                    }
                }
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
            if resolve_wiring {
                let mut ordered = HashMap::default();
                if self.resolve_wiring(&driver, &degree, &mut ordered) {
                    return self.order(false, &ordered);
                }
            }
            if self.processes.is_empty() {
                return Err(format!("combinational dependency cycle in `{}`", self.name));
            }
            self.order_feedback(&users, &degree, &mut order);
        }
        // order[dst] is the original index of the driver wanted at dst.
        // Follow each permutation cycle once. Swapping leaves its first
        // driver at the next destination, ready for the closing edge.
        // Fixed points also mark positions already visited.
        debug_assert_eq!(order.len(), self.comb.len());
        for start in 0..order.len() {
            let mut dst = start;
            while order[dst] != dst {
                let src = std::mem::replace(&mut order[dst], dst);
                if src == start {
                    break;
                }
                self.comb.swap(dst, src);
                dst = src;
            }
        }
        Ok(())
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
