//! Function units compiled at their first call.
//!
//! A program loaded in the process that compiled it keeps its function units
//! ([`crate::ir::SirProgram::functions`]) out of the image: each one's extern
//! address table slot first reaches a stub, which has the unit compiled with
//! the pipeline and options the image would have compiled it with, installs
//! the code, points the slot at it and continues the call. Later calls go
//! straight to the code. Meanwhile the units the called unit calls compile
//! too; a unit that neither the simulation nor a called unit calls is never
//! compiled.
//!
//! The image then holds [`LAZY_FUNCTION_OFFSET`] in those slots' kernel
//! offsets. It cannot be loaded again without the program it came from:
//! [`NativeProgramImage::validate`] rejects it. Images that are written out
//! or loaded again ([`NativeBackend::compile_image`]) compile every unit.
//!
//! A failed compile returns [`NATIVE_FUNCTION_COMPILE_FAILED`] as the call's
//! status, which propagates to the entry the simulation called;
//! [`LazyFunctions::failure`] gives the error.
//!
//! Until a unit's code is ready, its calls run in the interpreter, on the
//! image's state and call stack ([`crate::FunctionUnitTier::Tiered`]): a
//! call never waits for a compile. An interpreted unit calls the code of
//! the units that have code. The tiers switch only at calls; a frame is the
//! same bytes in both, so a call suspended in one resumes in the other.

use super::*;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::Condvar;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: the compile requests that threads running generated code hand the compile thread"
)]
use std::sync::Mutex;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: the compile thread fills a unit's code while generated code on the threads that called it waits for it"
)]
use std::sync::OnceLock;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: whether the compile threads are limited, which the tiered backend's compile worker sets while threads running generated code read it"
)]
use std::sync::atomic::AtomicBool;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: compile statistics the compile thread sums and the simulation reads"
)]
use std::sync::atomic::AtomicU64;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: the state bound of the units, which the images they serve lower and the compile threads read"
)]
use std::sync::atomic::AtomicUsize;

/// The call depth from which the calls of units switch tiers no more: an
/// interpreted unit's calls stay in the interpreter, whose calls take no
/// host stack, and a mixed call runs in the interpreter. Each switch nests
/// the host stack of a call, so a deep recursion that switched at every
/// call would exhaust it.
const SWITCH_DEPTH: u64 = 64;

/// The bytes of one stub: `mov edx, index; mov rcx, functions; mov rax,
/// entry; jmp rax`, padded with `int3`.
const STUB_SIZE: usize = 32;

struct LazyCode {
    /// Keeps the executable mapping alive while the table points into it.
    _code: jit_mem::JitCode,
    entry: usize,
}

/// The function units of a loaded program that compile at their first
/// call, and the code of those that did.
///
/// Compile threads, started at the first call, compile them: the caller's
/// stack may be deep in nested generated calls, and a compile thread has
/// the stack an eager compile worker has. The caller hands one the unit and
/// waits for its code. The other threads meanwhile compile the units the
/// called unit calls, which its caller is likely to call next; a call of a
/// unit such a thread is compiling waits for that compile.
pub(crate) struct LazyFunctions {
    compiler: Arc<Compiler>,
    /// The first extern address table slot of the function units.
    first_slot: usize,
}

/// A mixed-tier call needs the interpreter's program. Native-only calls
/// need the function bodies and a layout for placing their frame slots.
enum Source {
    Shared(Arc<LaidOutProgram>),
    Native {
        layout: Box<MemoryLayout>,
        functions: Vec<PackedFunction>,
    },
}

type Body = ExecutionUnit<RegionedAbsoluteAddr>;

/// An owned promotion has no interpreter reading the function bodies.
/// Keep the call graph and compile costs directly accessible, but expand
/// the blocks and register tables only on the worker compiling a body.
/// This is an in-process representation, never part of a saved image.
struct PackedFunction {
    body: Box<[u8]>,
    callees: Box<[usize]>,
    size: (usize, usize),
    effects: Arc<celox_sir::CallEffects<RegionedAbsoluteAddr>>,
}

fn size(unit: &Body) -> (usize, usize) {
    (
        unit.blocks.len(),
        unit.blocks.values().map(|b| b.instructions.len()).sum(),
    )
}

/// The units this body calls, each once, in the order of its blocks.
fn callees(unit: &Body, count: usize) -> Vec<usize> {
    let mut blocks = unit.blocks.iter().collect::<Vec<_>>();
    blocks.sort_unstable_by_key(|(id, _)| id.0);
    let mut callees = Vec::new();
    for (_, block) in blocks {
        for instruction in &block.instructions {
            if let celox_sir::SIRInstruction::Call { function, .. } = instruction {
                let callee = function.0 as usize;
                if callee < count && !callees.contains(&callee) {
                    callees.push(callee);
                }
            }
        }
    }
    callees
}

impl PackedFunction {
    fn pack(
        mut function: celox_sir::FunctionUnit<RegionedAbsoluteAddr>,
        count: usize,
    ) -> Result<Self, SimulatorError> {
        let unit = &mut function.unit;
        let callees = callees(unit, count);
        // Serde follows Arc pointers. Keep a single summary per callee
        // and restore the references from the same dense function IDs.
        let empty = Arc::default();
        for inst in unit
            .blocks
            .values_mut()
            .flat_map(|block| &mut block.instructions)
        {
            if let SIRInstruction::Call { effects, .. } = inst {
                *effects = Arc::clone(&empty);
            }
        }
        let body = postcard::to_allocvec(unit)
            .map_err(|e| codegen_message(format!("encoding lazy function: {e}")))?;
        Ok(Self {
            body: body.into_boxed_slice(),
            callees: callees.into_boxed_slice(),
            size: size(unit),
            effects: function.effects,
        })
    }

    fn unpack(&self, functions: &[Self]) -> Result<Body, String> {
        let mut unit: Body =
            postcard::from_bytes(&self.body).map_err(|e| format!("decoding lazy function: {e}"))?;
        for inst in unit
            .blocks
            .values_mut()
            .flat_map(|block| &mut block.instructions)
        {
            if let SIRInstruction::Call {
                function, effects, ..
            } = inst
            {
                let callee = functions
                    .get(function.0 as usize)
                    .ok_or_else(|| format!("invalid callee {function}"))?;
                *effects = Arc::clone(&callee.effects);
            }
        }
        Ok(unit)
    }
}

impl Source {
    fn layout(&self) -> &MemoryLayout {
        match self {
            Self::Shared(program) => program.layout(),
            Self::Native { layout, .. } => layout,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Shared(program) => program.sir.functions.len(),
            Self::Native { functions, .. } => functions.len(),
        }
    }

    fn body(&self, index: usize) -> Result<Cow<'_, Body>, String> {
        match self {
            Self::Shared(program) => Ok(Cow::Borrowed(&program.sir.functions[index].unit)),
            Self::Native { functions, .. } => functions[index].unpack(functions).map(Cow::Owned),
        }
    }

    fn callees(&self, index: usize) -> Cow<'_, [usize]> {
        match self {
            Self::Shared(program) => {
                Cow::Owned(callees(&program.sir.functions[index].unit, self.len()))
            }
            Self::Native { functions, .. } => Cow::Borrowed(&functions[index].callees),
        }
    }
}

/// What the compile threads share with the threads that call units.
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: generated code on any thread, lane workers included, requests units of the compile threads and waits for their code"
)]
struct Compiler {
    source: Source,
    /// The options the image compiled with, with the units' frames.
    options: SimulatorOptions,
    /// The state the smallest image the units serve allocates, which their
    /// code may use at most (see [`LazyFunctions::attach`]).
    native_memory_size: AtomicUsize,
    /// The most state the code of a compiled unit uses.
    required_state_size: AtomicUsize,
    /// One compile thread only, which compiles called units alone: an image
    /// is compiling meanwhile (see [`LazyFunctions::limit_threads`]).
    limited: AtomicBool,
    units: Box<[OnceLock<Result<LazyCode, String>>]>,
    requests: Mutex<Requests>,
    /// Signalled when a request arrives or the compile threads are to stop.
    requested: Condvar,
    /// Stops the compiles running when the functions are dropped.
    cancel: CompileCancel,
    compiled: AtomicU64,
    compile_nanos: AtomicU64,
    /// The interpreter's view of the units, unless only their code runs
    /// them (`RuntimeDiagnostics::function_unit_tier`).
    interpreted: Option<crate::backend::interp::ImageUnits>,
    /// The calls of units so far, which choose the tier of a call in
    /// [`crate::FunctionUnitTier::Mixed`].
    calls: AtomicU64,
    /// The calls the interpreter ran.
    interpreted_calls: AtomicU64,
    /// How long callers waited for code, in all.
    wait_nanos: AtomicU64,
    #[cfg(test)]
    fail_compiles: bool,
}

struct Requests {
    /// The units callers wait for, in the order the threads take them.
    called: VecDeque<usize>,
    /// The units called units call, the latest at the back, where the
    /// threads take them: the callees of the latest call are the likeliest
    /// to be called next.
    callees: Vec<usize>,
    /// What a unit's requests were so far.
    states: Box<[UnitState]>,
    stopped: bool,
    threads: Vec<std::thread::JoinHandle<()>>,
    /// The error of the first unit the interpreter failed to run.
    interpret_failure: Option<String>,
    /// The compile threads to start once not limited, from
    /// [`Compiler::threads`], which scans the program once for it.
    budget: Option<usize>,
    /// How many times the budget was computed.
    #[cfg(test)]
    budget_scans: usize,
}

#[derive(Clone, Copy, Default)]
struct UnitState {
    /// A unit that called it was called.
    callee: bool,
    called: bool,
    /// A compile of the callees took it before it was called.
    speculative: bool,
}

impl LazyFunctions {
    pub(super) fn new(
        program: Arc<LaidOutProgram>,
        options: SimulatorOptions,
        native_memory_size: usize,
    ) -> Self {
        Self::from_source(Source::Shared(program), options, native_memory_size)
    }

    /// Keep the function IDs and frame layout, and drop all other code
    /// generation inputs before publishing the scheduler.
    pub(super) fn for_promotion(
        mut program: LaidOutProgram,
        mut options: SimulatorOptions,
        native_memory_size: usize,
        cancel: &CompileCancel,
    ) -> Result<(Self, crate::ir::RuntimeProgram), SimulatorError> {
        options.diagnostics.function_unit_tier = crate::FunctionUnitTier::Native;
        let functions = std::mem::take(&mut program.sir.functions);
        let (runtime, layout) = program.into_runtime_and_layout();
        let count = functions.len();
        let mut packed = Vec::with_capacity(count);
        for function in functions {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            packed.push(PackedFunction::pack(function, count)?);
        }
        let source = Source::Native {
            layout: Box::new(layout),
            functions: packed,
        };
        Ok((
            Self::from_source(source, options, native_memory_size),
            runtime,
        ))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the state of `LazyFunctions`, which threads running generated code share with its compile threads"
    )]
    fn from_source(source: Source, options: SimulatorOptions, native_memory_size: usize) -> Self {
        let first_slot = options
            .x86_options
            .functions
            .as_ref()
            .expect("function options include the frames")
            .first_slot as usize;
        let len = source.len();
        let units = (0..len).map(|_| OnceLock::new()).collect();
        Self {
            compiler: Arc::new(Compiler {
                source,
                options,
                native_memory_size: AtomicUsize::new(native_memory_size),
                required_state_size: AtomicUsize::new(0),
                limited: AtomicBool::new(false),
                units,
                requests: Mutex::new(Requests {
                    called: VecDeque::new(),
                    callees: Vec::new(),
                    states: vec![UnitState::default(); len].into_boxed_slice(),
                    stopped: false,
                    threads: Vec::new(),
                    interpret_failure: None,
                    budget: None,
                    #[cfg(test)]
                    budget_scans: 0,
                }),
                requested: Condvar::new(),
                cancel: CompileCancel::new(),
                compiled: AtomicU64::new(0),
                compile_nanos: AtomicU64::new(0),
                interpreted: None,
                calls: AtomicU64::new(0),
                interpreted_calls: AtomicU64::new(0),
                wait_nanos: AtomicU64::new(0),
                #[cfg(test)]
                fail_compiles: false,
            }),
            first_slot,
        }
    }

    /// Serve the units to another image of the program, which allocates
    /// `native_memory_size` bytes of state too, unless the code of a unit
    /// compiled so far needs more; later compiles fit both.
    pub(crate) fn attach(&self, native_memory_size: usize) -> bool {
        let compiler = &self.compiler;
        let previous = compiler
            .native_memory_size
            .fetch_min(native_memory_size, Ordering::AcqRel);
        if compiler.required_state_size.load(Ordering::Acquire) <= native_memory_size {
            return true;
        }
        compiler
            .native_memory_size
            .fetch_max(previous, Ordering::AcqRel);
        false
    }

    /// Compile on one thread, called units only, while `limited`: an image
    /// compiles meanwhile on the threads the units would take. Callers do
    /// not wait for a compile, so the units' compiles only come later.
    pub(crate) fn limit_threads(&self, limited: bool) {
        self.compiler.limited.store(limited, Ordering::Release);
        if !limited {
            let mut requests = self.compiler.lock();
            // The threads start at the first call of a unit.
            if !requests.threads.is_empty() {
                // Some thread runs: a thread that does not start is no error.
                let _ = Compiler::spawn(&self.compiler, &mut requests);
            }
            drop(requests);
            self.compiler.requested.notify_all();
        }
    }

    /// Make every compile fail, for tests of how that failure surfaces.
    #[cfg(test)]
    pub(super) fn fail_compiles(&mut self) {
        Arc::get_mut(&mut self.compiler)
            .expect("no compile thread before the first call")
            .fail_compiles = true;
    }

    /// The number of function units, which take the image's first kernel
    /// slots.
    pub(crate) fn len(&self) -> usize {
        self.compiler.units.len()
    }

    /// The address the table slot of unit `index` holds before its first
    /// call: its stub in `stubs`, from [`Self::stubs`].
    pub(super) fn stub(stubs: &jit_mem::JitCode, index: usize) -> Result<usize, SimulatorError> {
        index
            .checked_mul(STUB_SIZE)
            .and_then(|offset| stubs.entry_ptr(offset))
            .map(|entry| entry as usize)
            .ok_or_else(|| codegen_message("function unit stub outside its code"))
    }

    /// The machine code of unit `index`, once it compiled.
    #[cfg(test)]
    pub(crate) fn code(&self, index: usize) -> Option<&[u8]> {
        let code = self.compiler.units.get(index)?.get()?.as_ref().ok()?;
        Some(code._code.image())
    }

    /// The number of units compiled so far.
    /// How many times the compile-thread budget was computed.
    #[cfg(test)]
    pub(crate) fn budget_scans(&self) -> usize {
        self.compiler.lock().budget_scans
    }

    /// The calls of units the interpreter ran.
    pub(crate) fn interpreted_calls(&self) -> u64 {
        self.compiler.interpreted_calls.load(Ordering::Relaxed)
    }

    pub(crate) fn compiled(&self) -> u64 {
        self.compiler.compiled.load(Ordering::Relaxed)
    }

    /// The number of compile threads started.
    #[cfg(test)]
    pub(crate) fn compile_threads(&self) -> usize {
        self.compiler.lock().threads.len()
    }

    /// Have the interpreter run the units, unless the options say only
    /// their code does, with the image's `extern_functions`. Before the
    /// first call only.
    pub(super) fn set_extern_functions(
        &mut self,
        extern_functions: &crate::dpi::ExternFunctionTable,
    ) {
        if self.compiler.options.diagnostics.function_unit_tier == crate::FunctionUnitTier::Native {
            return;
        }
        let compiler =
            Arc::get_mut(&mut self.compiler).expect("no compile thread before the first call");
        let Source::Shared(program) = &compiler.source else {
            unreachable!("native-only functions never use an interpreter");
        };
        compiler.interpreted = Some(crate::backend::interp::ImageUnits::new(
            Arc::clone(program),
            extern_functions.clone(),
            compiler.native_memory_size.load(Ordering::Relaxed),
        ));
    }

    /// Where a call of unit `index` runs: in the code at the entry it
    /// answers, in the interpreter for `None`, or nowhere, for a unit whose
    /// compile failed.
    /// A call `from_interpreter` past [`SWITCH_DEPTH`] stays there.
    fn choose(
        &self,
        state: *const u8,
        index: usize,
        from_interpreter: bool,
    ) -> Result<Option<usize>, ()> {
        use crate::FunctionUnitTier as Tier;
        let compiler = &self.compiler;
        let unit = compiler.units.get(index).ok_or(())?;
        let tier = compiler.options.diagnostics.function_unit_tier;
        if tier != Tier::Native && self.depth(state) >= SWITCH_DEPTH {
            if from_interpreter || matches!(tier, Tier::Mixed(_)) {
                Compiler::call(compiler, index);
                return Ok(None);
            }
        }
        match tier {
            Tier::Native => self.entry(index).map(Some).ok_or(()),
            Tier::Interpret => Ok(None),
            Tier::Tiered => {
                Compiler::call(compiler, index);
                match unit.get() {
                    Some(Ok(code)) => Ok(Some(code.entry)),
                    Some(Err(_)) => Err(()),
                    None => Ok(None),
                }
            }
            Tier::Split(mask) => {
                if index < 64 && mask >> index & 1 == 1 {
                    self.entry(index).map(Some).ok_or(())
                } else {
                    Ok(None)
                }
            }
            Tier::Mixed(seed) => {
                let call = compiler.calls.fetch_add(1, Ordering::Relaxed);
                if mix(seed ^ call) & 1 == 0 {
                    Compiler::call(compiler, index);
                    Ok(None)
                } else {
                    self.entry(index).map(Some).ok_or(())
                }
            }
        }
    }

    /// The call depth of the image whose state is at `state`.
    fn depth(&self, state: *const u8) -> u64 {
        let Some(stack) = self.compiler.source.layout().call_stack else {
            return 0;
        };
        // SAFETY: the call-depth word of a live image, which generated code
        // or the interpreter calling a unit does not use during the call.
        unsafe { state.add(stack.depth_offset).cast::<u64>().read_unaligned() }
    }

    /// Run a call of unit `index` with the frame at `frame` in the tier
    /// [`Self::choose`] chooses: the status of the call. A call from the
    /// stub, `from_stub`, points the unit's slot at its code once the code
    /// is the unit's tier for good.
    ///
    /// # Safety
    ///
    /// Generated code or an interpreted unit calls unit `index` of the live
    /// image whose state is at `state`, with the frame of the call at
    /// `frame`.
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the extern address table's slots, which generated code on any thread reads"
    )]
    unsafe fn call(&self, state: *mut u8, frame: *mut u8, index: usize, from_stub: bool) -> i64 {
        let entry = match self.choose(state, index, false) {
            Err(()) => return NATIVE_FUNCTION_COMPILE_FAILED,
            // SAFETY: forwarded from the caller.
            Ok(None) => return unsafe { self.interpret(state, frame, index) },
            Ok(Some(entry)) => entry,
        };
        if from_stub
            && !matches!(
                self.compiler.options.diagnostics.function_unit_tier,
                crate::FunctionUnitTier::Mixed(_)
            )
        {
            // SAFETY: the header holds the extern address table the caller
            // called through, whose function unit slots are atomic words.
            unsafe {
                let table = state
                    .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                    .cast::<*const AtomicUsize>()
                    .read_unaligned();
                (*table.add(self.first_slot + index)).store(entry, Ordering::Release);
            }
        }
        // SAFETY: the entry is the unit's code, compiled for this ABI: the
        // state pointer and the frame address, and the status as the result.
        let code = unsafe {
            std::mem::transmute::<usize, unsafe extern "sysv64" fn(*mut u8, *mut u8) -> i64>(entry)
        };
        unsafe { code(state, frame) }
    }

    /// Run a call of unit `index` in the interpreter, as [`Self::call`]
    /// runs its code, the calls it makes in their tiers: the status of the
    /// call.
    ///
    /// # Safety
    ///
    /// As for [`Self::call`].
    unsafe fn interpret(&self, state: *mut u8, frame: *mut u8, index: usize) -> i64 {
        let Some(units) = &self.compiler.interpreted else {
            return NATIVE_FUNCTION_COMPILE_FAILED;
        };
        self.compiler
            .interpreted_calls
            .fetch_add(1, Ordering::Relaxed);
        let native_calls = |callee: usize, state: *mut u8, frame: *mut u8| {
            // SAFETY: the interpreted unit calls `callee` with the image's
            // state and the frame it entered in the image's call stack.
            Some(match self.choose(state, callee, true) {
                Err(()) => NATIVE_FUNCTION_COMPILE_FAILED,
                Ok(None) => return None,
                Ok(Some(entry)) => unsafe {
                    std::mem::transmute::<usize, unsafe extern "sysv64" fn(*mut u8, *mut u8) -> i64>(
                        entry,
                    )(state, frame)
                },
            })
        };
        // SAFETY: forwarded from the caller.
        match unsafe { units.run(state, frame, index, Some(&native_calls)) } {
            Ok(()) => 0,
            Err(crate::interpreter::InterpError::Fatal(code)) => code,
            Err(error) => {
                let mut requests = self.compiler.lock();
                requests.interpret_failure.get_or_insert_with(|| {
                    format!("interpreting function[{index}] failed: {error}")
                });
                NATIVE_FUNCTION_COMPILE_FAILED
            }
        }
    }

    /// The error of the first unit the interpreter failed to run, or else
    /// of the first called unit that failed to compile. A unit compiled for
    /// its caller that fails holds its error until it is called.
    pub(crate) fn failure(&self) -> Option<String> {
        let requests = self.compiler.lock();
        if let Some(failure) = &requests.interpret_failure {
            return Some(failure.clone());
        }
        self.compiler
            .units
            .iter()
            .zip(&requests.states)
            .enumerate()
            .filter(|(_, (_, state))| state.called)
            .find_map(|(index, (unit, _))| {
                unit.get()?.as_ref().err().map(|error| {
                    format!("native code generation of function[{index}] failed: {error}")
                })
            })
    }

    /// The stubs of the units, one per unit in slot order.
    pub(super) fn stubs(
        self: &Arc<Self>,
        perf_map: bool,
    ) -> Result<jit_mem::JitCode, SimulatorError> {
        let context = Arc::as_ptr(self) as u64;
        let entry = enter_lazy_function as *const () as u64;
        let mut code = Vec::with_capacity(self.len() * STUB_SIZE);
        for index in 0..self.len() {
            let index =
                u32::try_from(index).map_err(|_| codegen_message("too many function units"))?;
            let start = code.len();
            // mov edx, imm32
            code.push(0xba);
            code.extend_from_slice(&index.to_le_bytes());
            // mov rcx, imm64
            code.extend_from_slice(&[0x48, 0xb9]);
            code.extend_from_slice(&context.to_le_bytes());
            // mov rax, imm64
            code.extend_from_slice(&[0x48, 0xb8]);
            code.extend_from_slice(&entry.to_le_bytes());
            // jmp rax
            code.extend_from_slice(&[0xff, 0xe0]);
            code.resize(start + STUB_SIZE, 0xcc);
        }
        jit_mem::JitCode::new_named_profiled(&code, "celox_lazy_function_stubs", perf_map)
            .map_err(|source| codegen_err(CodegenError::NativeMemory { source }))
    }

    /// The entry of unit `index`, which a compile thread compiles now unless
    /// one already did.
    fn entry(&self, index: usize) -> Option<usize> {
        let unit = self.compiler.units.get(index)?;
        Compiler::call(&self.compiler, index);
        let code = match unit.get() {
            Some(code) => code,
            None => {
                let start = Instant::now();
                let code = unit.wait();
                self.compiler.wait_nanos.fetch_add(
                    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
                    Ordering::Relaxed,
                );
                code
            }
        };
        code.as_ref().ok().map(|code| code.entry)
    }
}

impl Compiler {
    fn lock(&self) -> std::sync::MutexGuard<'_, Requests> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Record a call of unit `index`: have a compile thread compile it
    /// unless it is compiled, and the other threads the units it calls. The
    /// threads start at the first call; the unit holds an error if none
    /// starts.
    fn call(this: &Arc<Self>, index: usize) {
        let mut requests = this.lock();
        if std::mem::replace(&mut requests.states[index].called, true) {
            return;
        }
        if let Err(error) = Self::spawn(this, &mut requests) {
            drop(requests);
            let _ = this.units[index].set(Err(format!("no compile thread started: {error}")));
            return;
        }
        let compiled = this.units[index].get().is_some();
        if !compiled {
            requests.called.push_back(index);
        }
        if requests.threads.len() > 1 {
            // The callees of this call before those of earlier ones; its
            // first callee first.
            for &callee in this.source.callees(index).iter().rev() {
                let state = &mut requests.states[callee];
                if !state.callee && !state.called && this.units[callee].get().is_none() {
                    state.callee = true;
                    requests.callees.push(callee);
                }
            }
        }
        drop(requests);
        this.requested.notify_all();
    }

    /// Start the compile threads not yet started: one, which compiles only
    /// called units, while limited, else as many as [`Self::threads`]
    /// gives, the others also compiling the callees of called units. An
    /// error when not even one starts.
    fn spawn(this: &Arc<Self>, requests: &mut Requests) -> std::io::Result<()> {
        if requests.stopped {
            return Ok(());
        }
        let threads = if this.limited.load(Ordering::Acquire) {
            1
        } else {
            *requests.budget.get_or_insert_with(|| {
                #[cfg(test)]
                {
                    requests.budget_scans += 1;
                }
                this.threads()
            })
        };
        while requests.threads.len() < threads {
            let compiler = Arc::clone(this);
            let speculates = !requests.threads.is_empty();
            match std::thread::Builder::new()
                .name("celox-lazy-compile".into())
                .spawn(move || compiler.work(speculates))
            {
                Ok(thread) => requests.threads.push(thread),
                Err(error) if requests.threads.is_empty() => return Err(error),
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// How many compile threads to start: those an eager compile of the
    /// units would use, one of which compiles only called units.
    fn threads(&self) -> usize {
        let (blocks, instructions) = (0..self.source.len())
            .map(|i| match &self.source {
                Source::Shared(program) => size(&program.sir.functions[i].unit),
                Source::Native { functions, .. } => functions[i].size,
            })
            .fold((0, 0), |(blocks, instructions), (b, i)| {
                (blocks.max(b), instructions.max(i))
            });
        super::super::compile_resources::workers_with_state(
            self.options.optimize_options.compile_threads(),
            blocks,
            instructions,
            self.source.len(),
            super::super::compile_resources::layout_bytes(self.source.layout()),
        )
        .max(1)
    }

    /// A compile thread: compile requested units until stopped. It keeps a
    /// copy of the program's layout for the units to place their frame
    /// slots in. One that `speculates` also compiles the callees of called
    /// units while no called unit waits.
    fn work(&self, speculates: bool) {
        let mut layout = None;
        while let Some(index) = self.next_request(speculates) {
            self.units[index].get_or_init(|| self.compile(index, &mut layout));
        }
    }

    fn next_request(&self, speculates: bool) -> Option<usize> {
        let mut requests = self.lock();
        loop {
            if requests.stopped {
                return None;
            }
            if let Some(index) = requests.called.pop_front() {
                return Some(index);
            }
            if speculates {
                while let Some(index) = requests.callees.pop() {
                    let state = &mut requests.states[index];
                    if !state.called && self.units[index].get().is_none() {
                        state.speculative = true;
                        return Some(index);
                    }
                }
            }
            requests = self
                .requested
                .wait(requests)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Stop the compile threads and wait for them; compiles running stop.
    fn stop(&self) {
        let threads = {
            let mut requests = self.lock();
            requests.stopped = true;
            requests.called.clear();
            requests.callees.clear();
            std::mem::take(&mut requests.threads)
        };
        self.cancel.cancel();
        self.requested.notify_all();
        for thread in threads {
            let _ = thread.join();
        }
    }

    fn compile(&self, index: usize, layout: &mut Option<MemoryLayout>) -> Result<LazyCode, String> {
        let start = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.compile_code(index, layout)
        }))
        .unwrap_or_else(|_| {
            // The layout may still hold the unit's frame slots.
            *layout = None;
            Err("native function compile thread panicked".into())
        });
        self.compile_nanos.fetch_add(
            u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        self.compiled.fetch_add(1, Ordering::Relaxed);
        result
    }

    fn compile_code(
        &self,
        index: usize,
        layout: &mut Option<MemoryLayout>,
    ) -> Result<LazyCode, String> {
        #[cfg(test)]
        if self.fail_compiles {
            return Err("compile failure injected by a test".into());
        }
        let layout = layout.get_or_insert_with(|| self.source.layout().clone());
        let compiled = compile_function_unit(
            self.source.body(index)?.as_ref(),
            layout,
            &self.options,
            index,
            Some(&self.cancel),
        )
        .map_err(|error| error.to_string())?;
        // Recorded before the check, so that an image attached meanwhile
        // sees it; the check then fails or holds for both.
        self.required_state_size
            .fetch_max(compiled.required_state_size, Ordering::AcqRel);
        let allocated = self.native_memory_size.load(Ordering::Acquire);
        if compiled.required_state_size > allocated {
            return Err(format!(
                "the unit needs {} bytes of native state, the image allocates {allocated}",
                compiled.required_state_size
            ));
        }
        let unavailable = compiled.required_native_features & !current_native_feature_bits();
        if unavailable != 0 {
            return Err(format!(
                "the unit requires unavailable host features: {}",
                format_native_feature_bits(unavailable)
            ));
        }
        let code = jit_mem::JitCode::new_named_with_symbols_profiled(
            &compiled.code,
            &format!("function[{index}]"),
            &compiled.symbols,
            self.options.x86_options.diagnostics.perf_map,
        )
        .map_err(|error| format!("executable allocation: {error}"))?;
        let entry = code.fn_ptr as usize;
        Ok(LazyCode { _code: code, entry })
    }
}

impl LazyFunctions {
    /// Stop compiling and report what was compiled, once, without waiting
    /// for the compile threads: a compile in flight is abandoned, and the
    /// drop waits for them.
    pub(crate) fn finish(&self) {
        let reported = {
            let mut requests = self.compiler.lock();
            requests.called.clear();
            requests.callees.clear();
            std::mem::replace(&mut requests.stopped, true)
        };
        self.compiler.cancel.cancel();
        self.compiler.requested.notify_all();
        if !reported && self.compiler.options.x86_options.diagnostics.phase_timing {
            let requests = self.compiler.lock();
            let speculative = requests.states.iter().filter(|state| state.speculative);
            let unused = speculative.clone().filter(|state| !state.called).count();
            tracing::debug!(
                "[phase-timing] lazy_function_compile: {}/{} units, {:?}, {} for callers before their call ({unused} never called), callers waited {:?}, {} calls interpreted",
                self.compiled(),
                self.len(),
                Duration::from_nanos(self.compiler.compile_nanos.load(Ordering::Relaxed)),
                speculative.count(),
                Duration::from_nanos(self.compiler.wait_nanos.load(Ordering::Relaxed)),
                self.interpreted_calls(),
            );
        }
    }
}

impl Drop for LazyFunctions {
    fn drop(&mut self) {
        self.finish();
        self.compiler.stop();
    }
}

/// Where a function unit's stub jumps: run the call of unit `index` of
/// `functions` in its tier ([`LazyFunctions::call`]).
///
/// # Safety
///
/// Generated code calls it through a stub of [`LazyFunctions::stubs`], with
/// the state pointer and the frame address of a function call, while the
/// [`LazyFunctions`] the stub names is alive.
unsafe extern "sysv64" fn enter_lazy_function(
    state: *mut u8,
    frame: *mut u8,
    index: u64,
    functions: *const LazyFunctions,
) -> i64 {
    // SAFETY: the stub passes the live functions of its image.
    let functions = unsafe { &*functions };
    let status = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let index = usize::try_from(index).ok()?;
        // SAFETY: generated code calls unit `index` of its live image with
        // its state and the frame of the call.
        Some(unsafe { functions.call(state, frame, index, true) })
    }));
    match status {
        Ok(Some(status)) => status,
        _ => NATIVE_FUNCTION_COMPILE_FAILED,
    }
}

/// A well-mixed 64-bit function of `value` (SplitMix64's finalizer).
fn mix(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

#[test]
fn packed_body_preserves_operands_and_shares_recursive_call_summaries() {
    let mut b = celox_sir::SIRBuilder::new();
    let frame = b.alloc_bit(64, false);
    let arg = b.alloc_logic(129);
    b.emit(SIRInstruction::Imm(frame, celox_sir::SIRValue::new(0u8)));
    b.emit(SIRInstruction::Imm(
        arg,
        celox_sir::SIRValue::new_four_state(BigUint::from(1u8) << 128, BigUint::from(1u8) << 67),
    ));
    let effects = Arc::new(celox_sir::CallEffects {
        may_fail: true,
        ..Default::default()
    });
    for _ in 0..2 {
        b.emit(SIRInstruction::Call {
            function: celox_sir::FunctionId(0),
            frame,
            args: vec![(1, arg)],
            outputs: vec![],
            dst: None,
            effects: Arc::clone(&effects),
        });
    }
    let unit = b.flush_eu().unwrap();
    let function = celox_sir::FunctionUnit {
        unit: unit.clone(),
        frame: celox_sir::FrameLayout {
            size: 0,
            slots: vec![],
        },
        effects: Arc::clone(&effects),
    };
    let table = [PackedFunction::pack(function, 1).unwrap()];
    assert_eq!(&*table[0].callees, &[0]);
    assert_eq!(table[0].size, (1, 4));
    let decoded = table[0].unpack(&table).unwrap();
    assert_eq!(unit, decoded);
    for instruction in &decoded.blocks[&unit.entry_block_id].instructions[2..] {
        let SIRInstruction::Call {
            effects: actual, ..
        } = instruction
        else {
            panic!()
        };
        assert!(Arc::ptr_eq(&effects, actual));
    }
}
