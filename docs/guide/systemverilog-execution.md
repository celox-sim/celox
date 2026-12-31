---
outline: [2, 3]
---

# Running SystemVerilog designs

Choose an API for your design and see what the host can observe.
For language restrictions, see [SystemVerilog conformance and deviations](./systemverilog-reference).

## Processes and choice of API {#processes}

Use `Simulation` when a design needs a process. This includes `final`
procedures, `initial` blocks that read design state or call system tasks,
and procedures with timing controls. If you build a `Simulator` for
such a design, `SimulatorErrorKind::ProcessRequiresSimulation` identifies
the first process and its source location.

Both APIs apply constant initializers and can run combinational and
flip-flop logic. A flip-flop-shaped edge-sensitive `always` works in
both. A combinational `always` with an explicit sensitivity list runs
like `always @*` when the list or its part-selects cover exactly what
the statement reads and the body contains no timing control, nonblocking
assignment, subroutine or system task call, self-read or repeated store.
Other explicit sensitivity lists require a process.

`Simulator::tick` drives only the rising edge of its event. Each call
counts as one time slot for `$sampled` and deferred assertions, and
`$time` returns zero. `Simulation` runs every edge.

## Covergroup construction and sampling {#covergroups}

Use `Simulation` for declaration initializers such as `cg c = new;` and
for clocked sampling. In `Simulator`, construct the instance and call
`sample()` in a clocked procedure. The browser build (WASI) cannot run
covergroups.

Checkpoints restore coverage, loaded databases and the output path.
After the first instance is constructed, saving or loading a state file
fails with `StateError::Coverage`.

In a waveform, `%covergroup_site<n>` is the handle for a declaration.
Clocked instances remain live, including their enclosing objects for
embedded groups. Sampling from `always_comb` or `always @*` causes every
settle to evaluate all combinational logic. See
[reports](./systemverilog#coverage) and [sampling differences](./systemverilog-reference#deviations-standard-code).

## Host clocks and resets {#clocks}

Use `Simulation::add_clock` and `Simulation::schedule` for a clock or
asynchronous reset of an edge-sensitive `always`, or a one-bit top-level
input a process waits for. The process can name the input in an event
control such as `@(posedge clk)` or `@(clk)`, or read it in a `wait`
condition. The reference can be local to the top module, hierarchical,
or follow port connections and continuous assignments that copy the
whole signal unchanged.

For other signals `schedule` returns `NotAnEvent` and `add_clock` has
no effect. Use `modify` between runs for inputs used only as data,
`iff` conditions, multi-bit inputs and the operands of expressions
such as `@(posedge (clk & en))`.

With several tops, use the events from `named_events()` (such as
`hdl_top.clk`) with `add_clock_by_id` and `schedule_by_id`.
`force_signals` rejects event signals, including waited inputs.
If another event derives from a waited input, as with a gated clock
or inverted reset, the host steps through each edge of a clock on that
input. The scheduler cannot compile those edges into its time slots.

## Termination and `final` procedures {#final-procedures}

`$finish`, `$fatal` and an explicit `Simulation::finish()` run `final`
procedures once. An idle `step()` or the end of `run_until()` leaves
the Rust simulation available for further calls.

A `final` procedure follows the statement rules for functions (9.2.3).
Its own thread cannot use timing controls or call user tasks. It cannot
call a function that schedules an event that can become active only after
the function returns (13.4.4). No scheduled events run after termination.
A direct nonblocking assignment in `final` never applies its queued update.
Detached `fork … join_none` children initialize but never start.

In an `initial` block, `$stop` suspends the simulation. `is_stopped()`
returns true, the next call resumes execution, and taking a checkpoint
while suspended fails with `CheckpointError::Stopped`. In an `always`
process the host receives `RuntimeEvent::Stop`, just as it receives
`RuntimeEvent::Finish` for `$finish`. Batch hosts without an interactive
mode, including the VPI host, end the run at `$stop`.

## Reports and exit status {#reports}

The host receives `$info`, `$warning`, `$error` and `$fatal` calls as
`RuntimeEvent::Report` with severity, message, file, line, scope and
simulation time. This includes the default `$error` for an assertion
without a fail action. Only `$error` and `$fatal` fail a `celox` run.
`$fatal` also ends the simulation.

## Top-level modules {#tops}

To run several tops together (23.3.1), use Rust's `SimulatorBuilder::tops`
or repeat `celox run --top` for each top, such as `hdl_top` and `hvl_top`.
Multiple tops require SystemVerilog sources only and accept no parameter
overrides. Each selected top is an instance of its own name under
`$root` with unconnected ports.

- Hierarchical names, `%m`, waveform scopes, VPI and reflection start at
  each top (`hdl_top.dut`, `$root.hdl_top.dut`). `vpi_iterate(vpiModule, NULL)`
  returns the top modules as root scopes.
- Use `signal("hdl_top.clk")` or `child_signal(&[("hdl_top", 0)], "clk")`.
  The same naming applies to forced and live signals. `PreserveTopPorts`
  keeps the ports of every selected top.
- `named_signals()` includes the top name in each path.
  `named_hierarchies()` gives a hierarchy per top. `named_hierarchy()`
  gives `$root` with the tops as its children.

## Names visible to the host {#names}

| Source | Host name or lookup |
| --- | --- |
| Interface instance `h` with member `m` | `h$m` in the module that uses it |
| Top-level interface port | Expanded ports such as `bus$data` |
| Module with a generic `interface` port | A copy per connected interface, such as `M$I` |
| Instance array element `dut.u[3]` | Use the declared index, as in `child_signal(&[("u", 3)], "y")` |
| Package variable | `p::v` in `sim.signal(…)` |
| Compilation-unit variable | `$unit::v`, or `$unit[i]::v` when several units own variables. The file index `i` starts at zero. |

In SystemVerilog each file still uses `$unit::v` for its own variable.
Both the host and SV can use hierarchical names for signals, including
`string` variables.

## Heap and checkpoints {#checkpoints}

The heap holds strings, class objects, containers and the objects
returned by `process::self()`. Collection runs between time slots and
after each `tick`. A `string`, class handle, `process` handle or virtual
interface occupies 32 bits. An ended process keeps its status until
collection reclaims every handle that names it. Its storage can then
be reused.

Use `checkpoint()` and `restore()` to preserve heap objects, fork
children, process handles, random streams, pending strobe and monitor
state, and deferred assertion queues. Saving a portable state file
can fail in the following cases.

- A variable holds a class object, semaphore, mailbox or exposed
  `process` handle.
- A process waits for a named event, a current-slot trigger remains
  visible to `triggered`, or strobe output is pending.
- The design uses file I/O, source VCD controls or monitor tasks.
- Non-null class objects or dynamic containers are present, or pending
  NBA writes, host writes or event-wait baselines contain nonempty
  strings or object values.

Regenerate native images and serialized checkpoints made with earlier
heap or container layouts.

## Loop progress {#loop-progress}

If a run-time loop in `always_ff` stops making progress, a runtime
error identifies the loop variable.

## Memory files {#memory-files}

`$readmemh` and `$readmemb` open files at execution time (21.4), even
with cached JIT code or a native image. Relative names use the working
directory of the simulating process.

A load in an `initial` block that neither waits nor reads design state
before the load runs at instance creation in both APIs. Reading the
loaded words afterwards makes the block a process. Other loads run
at the statement, including each activation of `always_ff` or evaluation
of `always_comb`. The inferred-latch check treats every word a load
can reach as assigned.

Word-count warnings and load errors arrive as `RuntimeEvent::Report`.
An error ends the load, keeps previously loaded words and allows
simulation to continue.

| Destination | Load behavior |
| --- | --- |
| Associative array (21.4.1) | Integral indices and packed elements can each be up to 64 bits. Each word creates or replaces an entry at execution of the statement. The address is the index bit pattern (`@fffffffe` is `int` index -2). With no address arguments, file addresses can name any index. Invalid enum indices or values are errors. An expression selecting the array must have no side effects, so avoid `banks[i++]`. |
| Dynamic array or queue | Loads packed integral words of up to 64 bits within the current size. |
| Fixed-size array property of a class | Uses the declared indices. |
| Fixed unpacked array of enum words (21.4.2) | Loading stops at the first nonmember. The check uses the full element width and distinguishes X and Z in four-state members. |
