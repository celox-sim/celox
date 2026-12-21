# Simulator Architecture

Celox compiles Veryl and supported SystemVerilog RTL into executable simulation
kernels and runs them with an event-driven runtime. The architecture is
optimized for synchronous RTL verification rather than gate-level timing or
detailed delta-cycle emulation.

## System overview

```text
Veryl source ──────────┐
                      ├─► frontend analysis and hierarchy elaboration
SystemVerilog source ──┘
    ├──► direct interpreter plan ──► physical state layout ──► event-driven runtime
    ▼
symbolic logic (SLT) and dependency scheduling
    │
    ▼
Simulator IR (SIR) and backend-independent optimization
    │
    ▼
physical state layout
    │
    ├──► SIR interpreter
    ├──► native x86-64 code
    ├──► native AArch64 code
    ├──► Cranelift JIT code
    └──► WebAssembly
             │
             ▼
      event-driven runtime
```

Compilation uses distinct artifacts for each phase. Source-language objects do
not leak into optimization or code generation, and target-specific IR does not
leak back into SIR. See [Compiler Components](./compiler-crate-architecture.md)
for the crate and artifact boundaries.

## Tiered execution in the CLI

On x86-64 and AArch64, `celox run` uses `--backend tiered --jit auto` by
default. An eligible single-threaded Veryl or timed SystemVerilog testbench
starts directly from the bound frontend plan. A short test can finish before
any compilation is needed. During a longer run, hot entries can execute
generated code while a worker builds the native scheduler and the design.

The direct interpreter skips SLT and SIR. The background compiler uses both.
It consumes the original instance and declaration IDs, so sibling instances
and generated scopes keep their identities across layouts. Live processes
resume using the IDs of their suspension points. The worker prepares the
mapping before it needs access to the running simulation.

At a completed time slot, the runtime copies live state and restores the
scheduler's pending work. The native layout can give a register and a wire
driven by it the same physical location. Both retain a signal binding, but
only the register supplies its value. The runtime recomputes combinational
values, reestablishes the event baseline and continues at the same time.
It preserves the open waveform and host resources.

In `--report`, check `CELOX_SCHEDULER_JIT` for timed SystemVerilog or
`CELOX_TIERED_STATS` and `CELOX_TIERED_TIMELINE` for Veryl. A count of
compiled hotspot calls alone cannot tell you whether the design has
switched to native execution. See the [CLI guide](../guide/cocotb.md) for explicit execution
modes and options that select compilation up front.

## Direct interpretation

`SimulatorBuilder::build_interpreter` and the timed simulation builder
ask the frontend to bind the design to a `celox_frontend_core::direct::Plan`.
The plan contains typed expressions, source-ordered statements, clock domains
and resumable processes. Each instance owns a range of signal indices.
Connecting instances relocates local references and binds event aliases.
The plan checks driver ownership and orders combinational blocks by their
dependencies. This path skips SLT construction, SIR lowering and optimization.

The interpreter evaluates blocks on the simulation memory image. A clock
edge samples the right-hand sides before publishing register writes. A
blocking assignment in an input clock domain makes its result visible
in the active region, before a process suspended by `#0` runs.
Timed processes save their continuation in the image and use the runtime's
delay, event and nonblocking assignment queues. A delayed assignment samples
its value, destination range and delay together at issue time.

SystemVerilog fork branches have separate resume points. The runtime keeps
automatic locals alive for children that outlive their parent task. Named
events and guarded waits use the same activation records as the scheduler,
so checkpointing preserves both pending updates and the values captured
by suspended children. String expressions use the simulator heap. A
nonblocking character assignment captures the byte and index when issued
and updates the current string when the assignment takes effect.

Declaration initializers run before ordinary time-zero processes. The
interpreter folds a leading sequence of constant assignments into the
initial memory image. Once an initializer needs runtime evaluation, later
stores stay in order so they cannot change what that initializer reads.

A direct call captures the caller's inputs and reference targets before
rebinding the callee's arguments. In recursive calls, the caller keeps
its partially evaluated inputs in its own activation. For calls with
captured references, the shared direct body and native code both capture
the reference addresses before evaluating input values. SystemVerilog
leaves argument evaluation order unspecified (IEEE 1800-2023 §13.5).
Static locals keep their values across calls. On return, the interpreter
captures the result and output arguments, restores the locals and copies
the outputs to the caller. A wait on a function observes the signals read by
its body, including calls to other functions. A `ref` argument keeps the
identity of the caller's storage, even if the function passes the argument
on to another function. A function that launches detached children saves
the surrounding expression's operands in the calling process.

Static tasks share their formals across overlapping calls. Each suspended
caller keeps its own return point and output destinations. An automatic
task gives each call separate storage for its automatic formals.

The linker resolves hierarchical names after laying out the instance tree.
This lets two instances of the same module refer to different signals in
their respective parents. A package has one instance shared by its importers.
Reads, writes and event controls all use the owning instance's storage.
The linker follows chains of `ref` and `const ref` ports to that same storage.
It binds input patterns to the specialized port types and uses the child's
parameter values for defaults on open or omitted inputs.
Static interface members use ordinary signal and port connections. Virtual
interface handles select members by instance identity. The interpreter
checks for a null handle before accessing the selected member. Reports in
function bodies use the event sites of the instance that owns the function.

The RTL interpreter follows clock and reset connections through scalar
assignments to the external input. Module arrays preserve their declared
indices in signal paths. The declaration order determines which part of a
connected vector or unpacked array each instance receives.

Class instances and dynamic containers use the simulator heap. Object
handles can alias the same property. Each watched property has a change
counter so a write through one alias wakes a reader of another. Queue and
array updates publish a replacement handle to the receiver, preserving
previous copies. Randomization uses the heap's constraint solver and the
calling process keeps its random state in the simulation image. Process
control, formatting, scans and file operations suspend at a host call and
resume with the result in a private slot. A function that issues a request
runs in its caller's activation. Conditional branches and short-circuit
operators guard requests in their operands. An imported function resolves
`%m` relative to the instance that defines it.

A formatted scan captures the inputs and destination indices before the
host call. The process writes only the fields that matched, in argument
order. A blocked mailbox operation retries with the same message or
destination. A failed receive leaves the destination unchanged.

For `$strobe` and `$monitor`, the process registers a continuation that
evaluates the arguments at the end of the time slot. A file descriptor is
captured at registration. Monitors track change counters so that a signal
returning to its original value within a slot still triggers output.

Covergroups use the heap's coverage descriptors. The interpreter evaluates
each sampled operand once, then passes its value and unknown bits to the
heap in 64-bit words.

Array locators and reductions bind their iterator variables for the
duration of the call. A fixed array uses its declared bounds and evaluates
row selectors once. A dynamic array or queue uses the handle captured on
entry. The interpreter evaluates the projection for each visited element
and preserves the unknown bits when comparing keys for `unique`.

Each program instance groups its initial processes under a common status
slot. The scheduler runs them in the reactive region and uses the group
to terminate the right processes on `$exit`. A deferred assertion captures
its arguments when issued. Each child owns its pending reports, so a wait
that resumes in one child leaves its siblings' reports alone.

A direct build either binds the whole design or reports the binding error.
The builder selects compiler-backed modes such as mixed-language linking
and scheduled IR diagnostics before it starts lowering. Check
`sim.backend_ref().is_direct()` in Rust or look for
`interpreter plan direct=true` with `RUST_LOG=celox::interpreter=debug`
in the CLI.

### Switching during a suspended call

Consider a recursive task that passes an automatic local by reference and
then waits on a timer. Each invocation owns a distinct cell for the same
declaration. The return point identifies the call site. The direct runtime
keeps the caller's previous bindings in the suspended activation so a
nested call can update the original cell.

At a time-slot boundary, the runner follows the call chain from the
innermost frame outwards. It uses declaration and call-site IDs to fill
the corresponding native frames. Forked children that share a cell receive
the same heap handle. This preserves writes made by a sibling during a wait.
When sibling processes become runnable together, the runtime uses their
creation order even if it recycles a process slot.

For example, in `@(posedge bus[i] iff enabled)` the waiting task can hold
a private index while other processes drive the bus and the gate. Each
invocation keeps its own previous value of `bus[i]`. The simulator tests
`enabled` when the edge occurs, before the task continues. Changing
`enabled` alone cannot satisfy this wait.

For SystemVerilog on x86-64, the promoted scheduler can compile individual
functions on demand. A caller waits for machine code on the first call
if the function is still compiling. Subsequent calls reuse that code.
Dynamic UVM processes can continue to use the runtime event loop after
the switch. In that case `status=Promoted` and `compiled_slots=0` can both
appear in the same report. The first describes the transfer to native
code. The second counts time slots the compiled scheduler ran by itself. See the [CLI report fields](../guide/cocotb.md#select-execution-and-collect-measurements).

### Checking direct plans

Run `python3 scripts/check-interpreter-plans.py` to check the interpreter
cases selected by `crates/celox/vtest.toml`. Add `--all-sv` to include the
remaining SystemVerilog cases and `--output work/routes.tsv` to record the
build counts for each case. The check fails for any test failure or scheduled
build. Cases that stop before producing a plan, such as expected compilation
errors, appear separately as `no-plan-observed`. A case that builds multiple
designs counts as scheduled if any one of them takes that path.

On Linux, the interpreter CLI asks mimalloc to keep transparent huge pages
intact when purging memory. Explicit allocator settings take precedence.
For GNU/Linux targets the CLI build also probes the target headers and linker
for packed relative relocations (DT_RELR). When supported, the loader has
a smaller relocation table to process at startup. Neither setting changes
the allocator or linker flags of applications embedding the library.

To compare startup with the pinned xezim release, run these commands from the
repository root.

```sh
cargo build --release --locked -p celox --bin celox
nix develop .#xezim --command python3 scripts/bench-interpreter-startup.py --samples 41
```

The benchmark verifies direct execution before timing each design. It reports
median elapsed and CPU times for fresh processes, including parsing, setup
and the short simulation through `$finish`. Each simulation checks its result.

## Frontend and scheduling

The shared frontend owns language adapters, hierarchy elaboration, and the source
lookup information needed by diagnostics and public signal paths. The reusable
SystemVerilog parser and semantic analyzer remain isolated in
`celox-sv-analyzer`; its Celox lowering adapter lives beside the shared assembly
instead of depending on the Veryl adapter. For SIR compilation, combinational
expressions from either language are represented as symbolic logic trees (SLT).

The scheduler then:

1. flattens the elaborated hierarchy;
2. assigns source-independent state identities;
3. derives combinational dependencies and clock domains;
4. orders combinational work and detects dependency cycles;
5. lowers scheduled logic into SIR execution units.

After this transition, downstream phases use design identities and SIR rather
than Veryl parser nodes or SLT arena identifiers. The scheduling algorithm is
described in [Combinational Analysis](./combinational-analysis.md).

## SIR, optimization, and layout

SIR is the common source- and target-independent control-flow IR. It represents
bit-precise loads, stores, arithmetic, selection, and the execution units needed
for combinational and sequential phases.

Backend-independent passes simplify and reschedule SIR before physical addresses
are assigned. Layout then maps semantic state objects into regions of one
simulation buffer:

- **Stable** contains committed signal and register values.
- **Working** contains next-state values during split-phase sequential evaluation.
- **Sparse working metadata** tracks state that only needs selective commit.
- **Triggered bits** record event-producing changes.
- **Scratch** is backend-requested temporary storage when a kernel must be split.

Four-state objects store a value plane and a mask plane. Layout is immutable once
code generation begins, so every backend sees the same state representation.

See [SIR Reference](./ir-reference.md) and
[Optimization Architecture](./optimizations.md) for these layers.

## Backends

All backends consume laid-out SIR and implement the runtime's backend contract.

### Native x86-64

The default x86-64 backend lowers SIR to a private machine IR, performs
machine-level optimization and register allocation, and emits executable code.
Its instruction selection, allocation data, and executable-memory management are
not part of the shared compiler model.

### Native AArch64

The AArch64 backend owns its register policy, ABI lowering, and executable code
emission. Its machine IR and machine-level optimizations are intentionally
separate from x86. Both native backends may export opcode-free control-flow,
use/def, and register-constraint facts to shared allocation algorithms; those
facts are not a common machine IR.

On AArch64 the backend is included directly and selected as the default backend.

The simulator builder exposes the architecture-specific `build_x86_64` and
`build_arm64` entry points alongside `build_cranelift`. `build_native` is the
portable convenience entry point and routes to the backend for the compilation
target. Consequently, `build_arm64` is also available in Cargo cross-builds
targeting AArch64. Host-side generation of another architecture's images uses
the separate, default-off cross-codegen features and compilation/image API.
`arm64-codegen` selects AArch64 emission on an x86-64 target, while
`x86_64-codegen` selects x86-64 emission on an AArch64 target. The two features
are mutually exclusive.

### Native program images

The x86-64 and AArch64 compilers first produce a pointer-free
`NativeProgramImage`. Every generated evaluation function is copied intact into
one 16-byte-aligned code image; callable entries and event bindings are retained
as offsets from the image base. Internal branches, jump tables, constant tables,
and literal data remain inside their originating function blob.

The precompiled host runtime attaches the image by copying it once into
executable memory and resolving the recorded offsets into process-local function
pointers. The same artifact can therefore be copied to another address and
reattached without recompiling the design.

The image also carries a source-independent reflection table. It records the
elaborated instance tree and name-sorted signals, including their directions,
signedness, packed and unpacked dimensions, four-state representation, and
runtime state offsets. A precompiled runtime can therefore implement foreign
interfaces such as VPI without retaining the Veryl analyzer or compiler IR.

`NativeProgramImage` can also be serialized after a precompiled runtime
executable. A fixed-size EOF trailer records the container version, target ISA,
payload length, and checksum, so startup can find the design without parsing ELF
or another platform executable format. Replacing an attached design preserves
the runtime prefix and its file permissions. Container versions are validated
strictly; compatibility between different versions is not implicit.

`NativeProgramInstance` is the runtime-only entry point for the resulting
artifact. It discovers an image in arbitrary runtime bytes or at the end of the
current executable, maps the code into executable memory, allocates independent
state, and exposes reflection plus the native backend to foreign-interface
adapters. Loading and executing this path does not require source text or a
compiler artifact.

The VPI layer of the `celox` command (`celox::vpi`) exports the VPI C ABI directly on this instance.
It supports module/scope/signal handles, hierarchy iteration, common integer
and string properties, scalar and vector value access, and the callback regions
used by cocotb. The precompiled runtime loads cocotb's ordinary Icarus VPI
adapter and drives timers, phase callbacks, value-change callbacks, and native
clock/reset events without invoking the compiler. Delayed VPI writes and the
full IEEE object model remain outside the initial compatibility subset.

### Cranelift

The Cranelift backend translates SIR to Cranelift IR and uses Cranelift's JIT. It
is the native fallback where neither custom native backend is selected.

### WebAssembly

The WebAssembly backend translates the same SIR and layout into a Wasm module. It
supports both the Rust host path and the browser playground.

## Runtime execution

The runtime owns scheduling and observable simulator behavior. A simulation step
has four conceptual stages:

1. take all events scheduled for the current time;
2. detect clock edges and collect triggered domains;
3. evaluate next state from the current stable state;
4. commit updates and repeat combinational propagation until the step settles.

When several domains trigger together, evaluation and commit are separated so
that every domain reads the same pre-update state. If a committed result drives
another clock, the runtime discovers that domain and continues within the same
step. [Runtime Semantics](./cascade-limitations.md) describes this behavior and
its boundaries.

### Process kernels

A procedural process is compiled into a process kernel: one SIR execution unit
that runs the process from its last suspension point to the next. Each process
owns three hidden two-state state objects:

- a resume slot, which the kernel's entry block dispatches on with a `Switch`
  (two levels beyond 255 suspension points);
- a status slot, in which the kernel reports how it returned: a delay, an
  inactive-region delay, a wait, a still-pending wait, a staged nonblocking
  assignment, a yield, the end of the process, or `$finish`;
- a delay slot, which holds the wait amount, or the index of the wait or
  nonblocking site.

A suspension stores these slots and returns, so no backend needs a new
terminator. Kernels are never merged with each other or with a phase, and
every backend compiles each one as its own function, invoked through
`SimBackend::run_process`. `ProcessKernelBuilder` is the frontend interface:
`delay`, `inactive_delay`, `yield_now`, `suspend_wait` with `wake_if` and
`wait_level`, `nonblocking` and `finish`.

#### Watched and counted signals

A wait names its terms: a signal and the occurrence it waits for (any change,
a positive or a negative edge, IEEE 1800-2023 9.4.2 Table 9-2). Most signals
change at most once between two points at which the runtime checks them: a
scheduled or host write, a flip-flop publication, a continuous assignment
settling, or a kernel storing it once between suspensions. For these the
runtime keeps the value each waiting process last saw and compares, and
flip-flop domains keep today's edge detection.

A signal is *counted* when a unit may store it twice without a check in
between, so an intermediate value would otherwise be lost: a kernel storing it
twice between two suspensions or inside a loop without one, or an imperative
combinational unit storing it twice on one path (`y = 0; if (a) y = 1;`).
Frontends report such candidates with counter objects
(`watch::multi_store_candidates`, `CounterSlots`); assembly counts only the
candidates a flip-flop domain or a wait watches. It then rewrites exactly the
stores to them in kernels and combinational process units with
`watch::emit_watched`, which bumps changes/rises/falls counters around each
store in plain SIR. A counted domain triggers when its counter moves, and a
wait on a counted signal compares counters. Combinational process units run
only when an input changed (IEEE 1800-2023 9.2.2.2), so settling again never
repeats an intermediate write. Nothing else in the design changes.

#### Time slots

A time slot is a sequence of rounds. A round is the batch step described above
with a process phase in front of the flip-flop domains, following the regions
of IEEE 1800-2023 4.5:

1. apply the scheduled values of the time;
2. run the ready processes in declaration order, including those they wake,
   then settle once (the batch step's settle) and wake the processes the
   settled values satisfy; when only inactive-region (`#0`) processes remain,
   evaluate the domains triggered so far first and keep their nonblocking
   assignments for the NBA region;
3. evaluate and publish the triggered domains as in the batch step, and
   publish the processes' nonblocking assignments with them;
4. wake the processes the published values satisfy; they, and processes that
   waited for a zero `Delay`, run in the next round of the same time.

A process woken by an edge therefore runs before that edge's domains publish:
it reads flip-flop outputs from before the edge, and a process that drives a
flip-flop input at the same edge races with the flip-flop, as in
SystemVerilog. A round without ready processes, waiting processes or counted
signals does exactly the batch step, with the fused evaluate-and-apply and
parallel units. A domain evaluated twice before its nonblocking assignments
publish keeps the earlier evaluation's working state, and both publish in
order. Nonblocking assignments of kernels go through an ordered queue, or a
single pending value per site when the frontend knows that nothing else
assigns the destination.

`$finish`, from a kernel or from flip-flop or combinational code, ends a timed
simulation where it is: the scheduler propagates it as a control result, and
the simulator freezes so that evaluation, host writes and dumps change
nothing. A host write is an update of the current time; the next step settles
it at that time, then advances, so host writes never hold the simulation at
one time. Checkpoints, state files and exported schedules carry
the waiting processes with what each compares against, the ready and inactive
processes, the queued nonblocking assignments and the counter values counted
domains last triggered on; the slots and counters themselves are ordinary
state. The optimizer does not yet optimize kernels, but it treats their
accesses like those of FF domains, so identity aliasing and dead-store
elimination keep the state they use.

A running simulator retains the elaborated design, source lookup, runtime schema,
bound testbench bytecode, and compiled backend. The backend owns the finalized
layout. Frontend and optimizer state are discarded after compilation.

Veryl testbench expressions and resumable processes lower to SIR before
optimization and state layout, using the same process builder and code-generation
backends as SystemVerilog. Integer operations, including wide values, use normal
SIR instruction selection. Strings and floating-point operations use the shared
heap and numeric ABI. There is no separate testbench VM, assembler or Cranelift
compiler. Tiered execution promotes the DUT and testbench kernels together.

The compiled process stores its continuation before requesting a clock/reset
wait or a host service such as display, assertions, random generation or component
calls. A generated SIR scheduler resumes the TB kernels in declaration order,
tracks their clock waits, and advances all clock generators together. It composes
the same compiled clock-domain scheduler used by timed simulation. TB arithmetic,
settlement requests and ordinary clock progress stay inside generated code;
host services and bounded safe points return to the runtime so tiered compilation
can be adopted. Observed slots still use the runtime event queue when tracing,
components or other observers require it.

Scheduler continuations, saved process-local values, event baselines and clock
state have layout-owned homes. Wait releases precede runnable TB processes, which
run before the timestamp's clock edges. Simultaneous edges sample before commits;
tick limits drain pending falling edges and reset releases. The reference
scheduler remains available for differential checks. Compiler-only builds retain
the same lowering and serialized kernel metadata without requiring a host JIT.

## Public API boundary

The Rust `celox` crate is a facade over the compiler and runtime components. The
Node binding and TypeScript package expose that facade to user testbenches. API
options select compiler policy or runtime behavior, but callers do not construct
phase artifacts or depend on concrete backend internals.
