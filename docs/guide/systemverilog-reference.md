---
outline: [2, 3]
---

# SystemVerilog Conformance and Deviations

For setup and a first simulation, start with [SystemVerilog Support](./systemverilog).

## Baseline: IEEE 1800-2023 {#what-is-supported}

Celox implements SystemVerilog as specified by IEEE Std 1800™-2023.
This page does not restate the standard.
It organizes every difference into five categories:

1. **Unsupported features** have no implemented form.
2. **Partially supported features** work for specific forms, types or contexts.
3. **Narrow limitations** — specific edge-case restrictions in features that otherwise follow the standard.
4. **Intentional deviations** — split into [deviations affecting standard-conforming code](#deviations-standard-code) and [permissive acceptance of non-standard code](#deviations-nonstandard-code).
5. **Implementation-defined choices and the Celox execution model** — tool choices where the standard leaves behavior unspecified, plus Celox's Rust `Simulator` / `Simulation` split, host clocks, multiple top modules, checkpoints, memory files, mixed-language designs, and DPI-C registration.

### Conformance scope: standard vs. non-standard code

- **Standard-conforming code:** Valid IEEE 1800-2023 code that does not rely on any construct, limit, or deviation listed on this page executes as the standard specifies — or, if a feature is unimplemented, fails at compile time with an `Unsupported` diagnostic naming the construct and its tracking issue (or the frontend roadmap [#88](https://github.com/celox-sim/celox/issues/88)) rather than silently mis-simulating. Any unlisted difference on valid standard code is a bug; please [file an issue](https://github.com/celox-sim/celox/issues).
- **Non-standard code (default mode vs. strict mode):** Accepting non-standard code is less severe than mis-simulating valid standard code, so **default mode** intentionally accepts several common compatibility relaxations with warnings (see [Permissive acceptance of non-standard code](#deviations-nonstandard-code) and [`[diagnostics]`](./celox-toml.md#diagnostics)). In **strict mode** (`strict = true` / `--strict` / `.strict(true)`), those compatibility diagnostics become errors; **accepting any non-IEEE 1800-2023 code in strict mode (outside the explicit extensions documented below) is a bug** — please [file an issue](https://github.com/celox-sim/celox/issues).

Measured conformance is published on the [verification page](/verification/).

For SystemVerilog, **Not supported** lists forms allowed by IEEE 1800-2023.
For example, an interface can contain another interface instance, but
the standard forbids module instances inside interfaces (25.3).

## Unsupported features {#what-is-not-supported}

Celox does not implement the 16 programmable logic array (PLA) modeling
tasks (20.16). This includes synchronous and asynchronous calls such as
`$sync$or$plane` and `$async$and$array`.

Celox rejects `showcancelled` and `noshowcancelled` in `specify` blocks
(30.7.4.2). These declarations control how to display pulses when the trailing
edge would arrive before the leading edge.
Pulse limits and styles have [partial support](#partial-support).

## Partially supported features {#partial-support}

| Feature | Supported | Not supported |
| --- | --- | --- |
| Checker instantiation (17.3) | Module items that instantiate a checker declared at compilation-unit or module scope | Instantiations in procedural code |
| Module path pulse limits (30.7.1) | `specparam PATHPULSE$ = (2,6)` rejects pulses narrower than 2 time units, turns widths from 2 up to but excluding 6 into X and passes widths of 6 or more. A single limit sets both thresholds. `PATHPULSE$a$y` overrides the module default for the path from `a` to `y`. The first input and output select the limits for a multiple path declaration | Limits longer than the path delay, paths without one fixed delay and one pair of limits per output, vector outputs, edge-sensitive paths and SDF annotation |
| Pulse styles (30.7.4.1) | In four-state simulation, `pulsestyle_onevent y` starts X at the scheduled leading edge (the default). `pulsestyle_ondetect y` starts X as soon as the pulse is detected. Declare the style before the first path to `y` | On-detect filtering to X when the error limit is shorter than the path delay. Selected output bits or multiple style declarations for one output |
| System timing checks (31) | `$setup`, `$hold`, `$recovery` and `$removal` in `specify` blocks. `$setuphold` and `$recrem` accept two nonnegative limits and an optional notifier. See [timing restrictions](#ports-and-gates) | Negative limits, optional timestamp and timecheck conditions after the notifier, delayed terminals and other checks such as `$skew` |
| `disable` (9.6.2) | Named blocks and module-scope tasks in the same instance | Targets in another instance. See also [call and scope restrictions](#timing-controls) |
| Parallel blocks (9.3.2) | `fork` with `join`, `join_any` or `join_none` in `initial` and `always` processes | `fork` in `always_ff`. See [process scheduling](#timing-controls) for initialization and `final` |
| `inside` expressions (11.4.13) | Individual values, ranges, fixed arrays and subarrays, dynamic arrays, queues and associative arrays. Integral pairs use `==?`. Comparisons with a `real` or `shortreal` use `==` | Arrays of handles and fixed-array expressions with side effects |
| `case … inside` (12.5.4) | Individual values, ranges, fixed arrays and subarrays, dynamic arrays, queues and associative arrays. An associative array contributes its values. The first matching arm wins | Arrays of handles and nested dynamic containers |
| Assertion control (20.11) | `$asserton` and `$assertoff` without arguments in a module's `initial` block | `$assertkill`, `$assertcontrol` and arguments that select a scope or assertion. See [assertion controls](#sampled-values) |
| Formatted display (21.2.1) | `$display("%0t", $time)` | Printing a packed union with `%p`. See [formatting restrictions](#formatted-output-to-strings) |
| Value change monitoring (21.2.3) | `$monitor("%0d %b", v + 1, a[1])` reports changes in the argument values. Changing only `a[0]` does not trigger a report. Fixed array elements and packed slices are also supported | Time queries combined with variables, such as `$time + v`. See [monitor restrictions](#formatted-output-to-strings) |
| Optional system tasks and functions (Annex D) | `$sreadmemb` and `$sreadmemh` load memory from strings (D.14) | `$countdrivers`, `$save` and `$restart`, among others |

Annex D is informative. Its tasks and functions are optional (D.1).
Celox reports unimplemented calls by name even in unused code.

### Ports, nets, `defparam`, and gate primitives {#ports-and-gates}

Celox accepts `const ref` on module and program ports as a
read-only reference and issues one [`const_ref_port`](./celox-toml.md#diagnostics)
warning per declaration. Strict mode makes this an error. IEEE 1800-2023
port declarations use `ref` without `const` (23.2.2.1, 23.2.2.2).
Subroutine arguments may use `const ref` without a warning (13.5.2).

| Feature | Not supported |
| --- | --- |
| **Wildcard `.*` port connections** ([#442](https://github.com/celox-sim/celox/issues/442)) | Wildcard `.*` connections to a module defined outside the SystemVerilog sources (such as Veryl) |
| **`ref` ports (23.3.3.2)** | Connections to individual elements of fixed-size unpacked arrays; instance-array element-by-element slicing; queues with differing bounds; procedural `force`/`release` or `assign`/`deassign` targeting `ref` ports (or variables aliased by them); `ref` ports crossing a Veryl/SystemVerilog boundary |
| **Nets with multiple drivers (6.6.1–6.6.3)** | Shared ports with width conversions, variable outputs, hierarchical writes, forces on ports, or switch networks; drive strengths on `wand`, `triand`, `wor`, and `trior` with multiple drivers (28.12.4); pull or supply ports with several drivers; drivers calling a function with a data-dependent loop; in 2-state simulation, X literals and Z literals outside simple wire or tri drivers |
| **Undriven nets and `inout` ports** | Top-module `inout` ports; internal nets without a driver ([#460](https://github.com/celox-sim/celox/issues/460)) except undriven bits of a net with an independent delay |
| **Gate and switch primitives (Clause 28)** | Cross-module switches except passive `tran` links between inout ports on local wires. Independently delayed nets, concatenated three-state gate outputs, wired and user-defined resolution and dynamic selects. Switch elaboration has a topology limit. Multiple drivers on three-state gates or MOS switches with wired logic, concatenated targets or calls in their inputs (28.12.2). |
| **Timing specifications (6.20.5, 30–32)** | Real specparams in guards, distributed delays, overlapping drivers, nonscalar timing check notifiers, sequential feedback, and unlisted trigger edges. SDF excludes entries other than IOPATH delays. |
| **`defparam` assignments** | Paths starting at `$root` or outside the enclosing module, interface instances, and parameters of the statement's own scope |
| **`let` declarations (11.12)** | `let` at compilation-unit scope or in packages, checkers, or clocking blocks; shadowed free names other than signals or scalar value parameters of the declaring module |

### Design configurations {#configurations}

Configurations use only the `work` library. Library maps, nested configurations, and instance paths through generate blocks or arrays are unsupported. Overrides can reference literal configuration localparams and immediate-parent parameters. Indices in qualified parameter paths must be literals or configuration localparams.

### Hierarchical references {#hierarchical-references}

| Aspect | Not supported |
| --- | --- |
| **Variables, nets, and continuous assignments** | Hierarchical net drives involving force, external top-level inputs, bidirectional connections, mixed local strengths, or competing X/Z drivers in two-state mode; hierarchical references in port connections; named blocks with local typedefs or imports; structure members of another scope other than packed structs or arrays of packed structs; class-typed signals; names starting inside a generate block relative to it |
| **Subroutine calls (23.8)** | Subroutines whose formals, result, or named variables are `real`, `shortreal`, class, or `event` typed; two modules calling each other's subroutines. Calls whose targets are at different relative paths or depths in different instances of the caller. |
| **Parameters (23.6)** | Parameters other than integral, `real`, `shortreal`, or `realtime`. |
| **Static subroutine variables (`f.v`, 23.6)** | Access through an instance, package, or named block; static variables of unpacked structure type |
| **Upward names from interface bodies (23.8)** | Upward lookup when reached through an interface port, or inside an interface instance declared within another interface's body |

### Interfaces {#interface-restrictions}

An interface can share a variable with its caller through a `ref` port
(23.3.3.2). For example, given `interface Bus(ref int data);`, the
declarations `int value;` and `Bus b(value);` make `b.data` and `value`
refer to the same storage. Celox accepts whole variables of equivalent
type, including unpacked structures.

The same rule applies to `interface Channel(ref mailbox messages)`.
A modport can also expose
a variable by reference (25.5). With `modport reader(clocking cb, ref messages)`
and a port `Bus.reader p`, a monitor can wait on `@(p.cb)` and replace the
mailbox with `p.messages = new()`. The interface sees the new handle. Copies
of the previous handle still refer to the original mailbox.

| Aspect | Not supported |
| --- | --- |
| **Declarations** | Implicit nets, macros, and compiler directives inside an interface; recursive specializations or nesting beyond 64 levels; variable declaration initializers on members of an interface array; default lifetime (`interface automatic`) differing from the using module |
| **Modports and connections** | `inout`, expression ports, and `export` in modports. Binding an interface declaration’s `ref` port to a fixed array element such as `a[1]`. Writes through a port without a modport from generate constructs or module subroutines outside the call tree of a DPI export. Member connections from a modport-less port to a non-ANSI module |
| **Dependencies, names, and identifiers** | Member references in parameter, constant, type, or member declarations of an interface used through a port; paths through named generate blocks (`g.h.x`); shadowing an interface instance or port in an inner scope; user identifiers containing `$` or non-simple escaped identifiers in designs with interfaces (`$` is reserved for interface expansion) |

### Virtual interfaces {#virtual-interfaces}

| Aspect | Not supported |
| --- | --- |
| **Declarations, parameters, and access** | Virtual interfaces of interfaces with type parameters or non-integral-constant parameter values; nested interface instances reached through a virtual interface |
| **Event controls and `wait`** | `wait` through a virtual interface held by an automatic variable, subroutine argument, or class property of an automatically held object |

### Programs {#programs}

| Aspect | Not supported |
| --- | --- |
| **Program declarations (Clause 24)** | Nested programs with ports, programs inside interfaces, anonymous programs, and implicit top-level programs |

Program region and `$exit` differences are listed under [Deviations affecting standard-conforming code](#deviations-standard-code).

### Bind directives {#bind-directives}

| Aspect | Not supported |
| --- | --- |
| **Bind directives (23.11)** | Bind target instance lists (`bind m: u1, u2 ...`) and target instances (`bind top.u ...`); bind directives in generate blocks; instantiations whose actuals name an interface port or interface instance of the target or of the scope holding the directive |

A bind directive binds once however many instances of the module holding it the design has, whereas the standard makes a second binding of the same name an error, and its instantiation also sees the declarations of `$unit` that the target scope sees, which the standard hides from it.

### Unpacked structures {#unpacked-structures}

| Aspect | Not supported |
| --- | --- |
| **Storage and contexts** | Nets, parameters, and `static`, `rand`, or `const` class properties |
| **Fixed-size array members** | Arrays of unpacked tagged unions or class handles. Arrays of unpacked structs that contain dynamic containers or class handles. Initializers on the array member itself. Structs with array members on ports or as function results. Passing such structs by reference, except when all array members are arrays of unpacked structs. |
| **Dynamic container members (7.2.1)** | Declared initial values on container members; fixed-size arrays of dynamic containers (`int a[2][$]`); `%p` of a struct with a container member; fixed-size arrays of such structs; mutating a container member of a struct stored inside another container (`q[i].m.push_back(x)`, `q[i].m[j] = x`, `q[i].m = x` — read-only there) |
| **Fixed-size arrays of structs** | Ports connected to expressions, slices or dynamically sized arrays. Arrays on `ref` and `inout` ports. Arrays of structs with dynamic containers or class handles |
| **Member initial values (7.2.2)** | Typedef member initializers that depend on a real parameter. Initializers on enum, array, container or other nonnumeric members. Whole nested-struct member initializers. Scalar struct ports with member initializers. |

### Procedural `force`/`release` and `assign`/`deassign` {#procedural-force-and-assign}

| Construct | Not supported |
| --- | --- |
| **Procedural `force` / `release` (10.6.2) — placement and targets** | In functions or `final`. Concatenations, `string` or handle targets; top-module input ports; targets also forced by host `Simulator::force`; interface members written by another instance through an interface port; individual elements of fixed arrays written by several edge-triggered processes; variables written by delayed NBAs; targets read and written by the same `always_comb`/`always_latch`/`always @*` block or assigned whole by an `always_comb` running as a process; overlapping forced parts when one force RHS reads a variable |
| **Procedural `force` / `release` — RHS expressions** | Side effects, functions other than single expressions of input arguments, and system calls other than numeric conversions and constant-argument `$urandom`/`$urandom_range`. Expressions reading static variables local to a procedural block or task |
| **Procedural `assign` / `deassign` (10.6.1)** | In functions, automatic tasks, or `final`. `string`, handle, or block-local static targets; targets also assigned by `always @*`; RHS with side effects, subroutine/system-function calls, or reads of static block locals |

Forcing an instance's input port forces that port rather than the connected net; a write to a forced target through a hierarchical name from a module that does not force it is not overridden; and a run-time-indexed write to a forced unpacked array preserves the forced bits of that element.

### Delays {#continuous-assignment-delays}

| Form | Not supported |
| --- | --- |
| **Intra-assignment timing (10.4.2)** | Targets other than packed integrals or scalar `real`, `shortreal`, `realtime`, and `string` variables. [Event control restrictions](#timing-controls) also apply. |
| **Continuous assignment delays (`assign #d`, `wire #d w = expr`)** ([#444](https://github.com/celox-sim/celox/issues/444)) | Negative amounts; unpacked aggregate destinations; dynamic destination selects; non-integral destinations; RHS functions other than single expressions of input arguments |
| **Independent net delays (`wire #d w;`)** | Delayed nets in instance port connections; delayed `input` or `inout` ports; unpacked or non-integral delayed nets; drivers with dynamic destination selects |

### Event controls and waits {#timing-controls}

The standard prohibits `fork` in `always_comb` (9.2.2.2).
When a declaration initializer calls a function containing `fork … join_none`,
Celox reports a run-time error only if the call reaches the fork (13.4.4).
A `fork … join_none` in a [`final` procedure](#final-procedures) initializes
its child processes, but they never start.

Use `process::self()` to get a handle to the current process. SystemVerilog
forbids constructing or extending the built-in `process` class (9.7).
A function cannot suspend its own process or call the `await()` task
directly (9.7, 13.4).

| Construct | Not supported |
| --- | --- |
| **Named blocks and `disable` (9.3.4, 9.3.5, 9.6.2, 23.8)** | Forks with `join_none`, overlapping activations, process-sensitive operations, or multiple call sites for an enclosing task. Task targets outside module scope. For ordinary tasks without a DPI import or export, indirect, reentrant, detached, or process-sensitive calls. Labels on non-block statements and other hierarchical paths. Module-qualified targets in generate or subroutine scopes, under intervening named scopes, or with conflicting names |
| **General `@(...)` event expressions** | Impure function calls and named-event `iff` conditions reading class properties or static task arguments |
| **Class properties in `@(...)`** | Class properties inside a larger expression, through a function, or in a container held by a property; an `iff` on a property item reading anything written outside the waiting process; an expression item, or an `iff` other than a 1-bit variable, in the same event list as a property item |
| **`wait (condition)`** | Conditions that read a static task argument, `rand_mode()`, or `constraint_mode()`. Conditions that read class properties and call an effectful function, read the time, or use random numbers. Read-only calls to `mailbox.num()` and `process.status()` are supported |
| **Fork-shared automatic locals** | Compound event expressions with mixed global/static dependencies, foreign calls, functions retaining scratch state, or implicit writes to a watched operand from a function, seed/plusargs result, or system task such as `$readmemh` |

### Clocking blocks {#clocking-blocks}

A modport can expose a clocking block (25.5). For example, given
`modport driver(clocking cb)` and a port `Bus.driver bus`, a process can
wait on `@(bus.cb)`, read a sampled input such as `bus.cb.ready` or drive
an output with `bus.cb.data <= value`. Each access follows the direction
declared in `cb`.

| Aspect | Supported | Not supported |
| --- | --- | --- |
| Declarations (14.3, 14.4) | Named and default clocking blocks, including blocks exposed through interface modports | `$global_clock` (14.14), property, sequence and `let` declarations in a clocking block, named local clocking blocks in generate blocks |
| Clockvars (14.5) | Sampling inputs and driving outputs, including connections to constant slices and concatenations. A block can sample an unpacked structure variable directly as an input. Through a modport that exposes the block, a reader can access the whole sample or individual fields, even through a virtual interface | Other uses of unpacked structures, containers (including those inside structures), and unpacked arrays of structures, real numbers, strings, events, class handles or unpacked unions |

### Named events and mailboxes {#named-events}

Named events (15.5) support triggers, event controls and `wait (e.triggered)`.
Celox does not support arrays of events, event ports, event members of
unpacked structures, functions returning an `event` or `triggered` in a
`wait` that requires separate pattern setup.

#### Mailboxes {#mailboxes}

Both kinds support `put`, `get`, `peek`, their nonblocking `try_` forms
and `num`. They differ in when the message type is checked (15.4).

| Declaration | Type checking |
| --- | --- |
| `mailbox m` | Each message keeps its type. If the destination type does not match the first message, `get` and `peek` report a run-time error. `try_get` and `try_peek` return a negative value and leave the message in place. An empty mailbox returns zero for these two calls. |
| `mailbox #(T) m` | Celox checks calls against the declared message type `T` at compile time. |

Message types include integral types, `real`, `shortreal`, `chandle`,
strings, virtual interfaces and handles to classes, mailboxes, semaphores,
processes and events.

IEEE 1800-2023 requires a singular message expression (6.4, 15.4.3–15.4.8).
For example, `m.get(q[i])` can write one element of an integer queue.
An entire unpacked array, structure or union is an aggregate.
A call such as `m.put(packet.id)` can send an integer member even if
the member has a declared initial value.

As an extension, Celox accepts some whole unpacked structures as messages.
The extension excludes structures with member initializers.

### Classes {#classes}

| Aspect | Not supported |
| --- | --- |
| **Parameters and specializations (8.25)** | Anonymous enum, struct, or union types as value or type parameters; module-local classes as type arguments to package-class specializations |
| **Properties and member access** | `real` properties; `const` dynamic container properties; packed-struct members of a property; whole unpacked-struct property reads through a receiver with side effects outside argument binding |
| **Array properties with only fixed dimensions** | `static` or `randc` fixed-size array properties; bounds outside `int`; a fixed array of unpacked structs without container storage as an assignment source; comparing with arrays other than another such property or a directly named non-struct array variable; keyed assignment patterns; unpacked array concatenations containing an array item; direct assignments to slices; passing a whole fixed array property to a SystemVerilog `ref`, `output` or `inout` formal; unpacked-struct locator methods when the range is not `[0:N-1]` |
| **Assignments, arguments, and overrides** | Nonblocking assignments to properties; whole fixed array properties as `output` or `inout` arguments to SystemVerilog subroutines; virtual method overrides of classes declared outside the module that read module variables/ports other than scalar integrals, packed integral vectors or class handles, static variables, or call module subroutines reading module variables |
| **Virtual method dispatch (8.20)** | A virtual method call, in another scope, on an object of a class a module declares or of a specialization a module makes of a package class template: a fatal error naming the method, and the `$cast` of such an object fails |
| **`$cast` (6.24.2)** | `$cast` to a variable that is not a class handle |

### Randomization, constraints, and `randsequence` {#randomization}

| Operation | Supported | Not supported |
| --- | --- | --- |
| Scope `randomize()` / `std::randomize()` (18.12) | `std::randomize(op) with { op != IDLE; }` chooses a named value of an enum. The same rule applies to the unqualified call | `with` constraints on real variables or variables wider than 64 bits. Enums whose named values Celox cannot resolve to known bits. Unpacked array arguments |
| Class properties (18.3–18.4) | Integral properties and arrays, including constrained fields wider than 64 bits. Fixed arrays of class handles | Unpacked structure properties, static `randc` properties, `randc` arrays and arrays of real numbers. Enums whose named values Celox cannot resolve to known bits. `randc` domains over 16 bits or 65,536 enum members |
| Constraint expressions (18.5) | Division and remainder, reductions, XNOR, concatenation, replication, fill literals, `?:`, `->`, `<->` and open-ended `inside` ranges such as `[4:$]` | On values wider than 64 bits, multiplication, division, remainder and variable shifts. Constrained values over 65,536 bits |
| Array constraints (18.5.4, 18.5.7) | `unique` on arrays or slices, packed `foreach`, bit-selects and indexed part-selects such as `word[i +: 4]` even on vectors wider than 64 bits, and array reductions with a `with` clause | `unique` on associative arrays or an array member of another object reached through a handle. A solver-chosen index into an array of more than 1,024 elements. Dynamic packed selects whose index expression is wider than 64 bits |

| Feature | Not supported |
| --- | --- |
| **Other constraint expressions (18.5)** | Four-state static properties read as state and four-state members of other objects. Static properties of an object reached through a `rand` handle. `dist` with `default :/`, solver-dependent weights or `:=` range bounds. `$countbits` with nonconstant control bits. Class function calls in loops, inline constraints or other calls. Multi-statement constraint functions on child objects. Typed parameters in constraints. Associative arrays, caller arrays and nested arrays in `inside` sets |
| **Inline `randomize() with { .. }` (18.7)** | Aggregate caller-scope inputs; typed parameter inputs; `local::` naming a property of the caller's class; caller expressions computed from a random variable (`memory[h.addr]` with `rand addr`); unqualified receiver `static` properties (rejected rather than falling back to a caller variable of the same name) |
| **`randsequence` (18.17)** | Recursive productions; non-`input` formals; formals or values of unpacked, dynamically sized, or `event` types |

See [Random numbers](#random-numbers) for the solver policy, `soft`, `dist`, `solve before`, 4-state constraint semantics, constraint function calls, and the `rand join` bias formula.

### Dynamic containers {#dynamic-containers}

| Aspect | Not supported |
| --- | --- |
| **Container and nesting shapes** | Container ports; `const` containers |
| **Element types** | Named `event` elements |
| **Associative array keys** | Wildcard `[*]` and key types other than integral types, `string`, class handles, `process` handles or virtual interfaces |
| **Literals, `new[]`, and assignments** | Dynamic-array slices and assignments to queue slices outside DPI-C calls. Keyed patterns for dynamic arrays and queues, except the default-only constructor form. Associative arrays as sequences in concatenations. Compound element assignments with side effects in the receiver or index, or with string, handle, or container elements. |
| **Ordering and comparison (7.12.2)** | Ordering multidimensional fixed arrays or fixed array variables of unpacked structs; comparison of containers of unpacked structs with dynamic-array, queue, or associative-array members |
| **Queries and subroutine formals** | Type queries (`$bits`, …) on `string`- or class-valued queue pop results; queries selecting a nested variable-size dimension or using a nonconstant dimension number on mixed arrays. Inner-dimension queries on other dynamic containers. Associative bound queries; function return values of container type; class properties or container elements as `output`/`inout` actuals; actuals whose element type differs from the formal's |

### Reference arguments {#reference-arguments}

| Aspect | Not supported |
| --- | --- |
| **Qualifiers (13.5.2)** | `ref static` |
| **Actual arguments** | Elements of nested containers or fixed-size array class properties, and elements stored as unpacked aggregates or wide records |
| **Operations on `ref` formals** | Partial (bit/part-select) writes to a formal bound to a class property or its member; selects on a formal bound to an array element at a run-time-only position |

### Deferred assertions, assertion controls, and sampled values {#sampled-values}

| Feature | Not supported |
| --- | --- |
| **Deferred immediate assertions (`assert #0`, `assert final`, …)** | A user subroutine call as the pass or fail statement |
| **Assertion control tasks (20.11)** | `$assertkill`, `$assertcontrol`, action control tasks (`$assertpasson`, …), and level/scope/assertion arguments; calling `$asserton`/`$assertoff` in a package or `$unit` (assertions in package subroutines/classes are not controlled); calling them from `always_comb`/`always_latch` when any procedure other than `initial` or an edge-controlled one also calls them; combining them with multi-path concurrent sequences (`##[m:n]` or `or`) |
| **Sampled value functions (16.9.3, 16.9.4)** | Explicit clocks outside continuous value-change expressions, complex clock events, nested calls (`$past($past(a))`); operands reading an unpacked array; calls other than `$sampled` and pure DPI functions in the operands of `$past`/`$rose`/`$fell`/`$stable`/`$changed` in concurrent assertions; global clocking past sampled value functions in procedural code; future samples in multi-tick properties |

### Concurrent assertions {#concurrent-assertions}

| Aspect | Not supported |
| --- | --- |
| **Directives and placement** | Procedural concurrent assertions outside single-edge `always` blocks or requiring multiple ticks, a different clock or local variable capture, default clocking for assertions inside generate blocks |
| **Single-clock sequences and properties** | Repetition outside a positive Boolean repeat with optional adjacent `##1` Boolean operands; sequence operator `within`; `intersect` of sequences that never match on one tick; multi-path sequences in an implication antecedent, in `expect`, or with local variables/match items; `disable iff` in `expect` or multiclocked sequences; `iff` with multi-cycle or named operands or chained `a iff b iff c`. |
| **Until properties (16.12.12)** | Operands other than Boolean expressions (sequences, properties, instances of named sequences); an until property as an operand of another property operator (`(a until b) until c`, `iff`); until properties in `expect`; until properties in a design that calls an assertion control task (20.11) |
| **Multiclocked sequences (16.13)** | Multiclocked sequences inside implications, with `disable iff`, or with local variables/match items; dynamic event handles as clocks; nesting beyond 64 groups |
| **Named properties and sequences** | Sequence formals and typed property formals, property arguments in nested instances, declarations in other scopes or generate blocks; instances of named sequences clocked differently or with local variables inside a multi-cycle sequence |
| **Function calls in assertions (16.6)** | Side-effect-free functions with `const ref` formals or calls to string methods or static class methods. DPI functions without a `pure` declaration even when they have no side effects. Only pure DPI functions and `$sampled` can be called in operands of `$past`/`$rose`/`$fell`/`$stable`/`$changed` |
| **Action blocks** | Timed or nonblocking action statements and a `fork` in the action itself; suspending, event-triggering, or process-controlling calls, including tasks that fork |

### Coverage groups {#covergroups}

| Aspect | Not supported |
| --- | --- |
| **Declarations (19.3, 19.4)** | Cross-file `covergroup extends` (derived and base classes must be in the same compilation unit), declarations in checkers or loop generate blocks, or construction/sampling through module type parameters. Interface covergroups cannot be used from outside the interface, through class properties, or by subroutines called through virtual interfaces. Classes declared in an interface cannot embed or use its covergroups. An interface instantiated in or bound into another interface cannot construct or sample its own covergroups. |
| **Coverpoints (19.5)** | Enums with X/Z enumerators, and clockvars read through an interface instance. |
| **Bins (19.5)** | Constant transition repetition counts above 65,535. Ignored or illegal transitions cannot coexist with wildcard transitions spanning more than 65,536 ranges. Bin arrays and filtered bins have the same wildcard range limit. A `with` filter on bin arrays, `ignore_bins`, or `illegal_bins` cannot enumerate more than 1,048,576 constant values. Set expressions are limited to constant/class/fixed-size 1D integral or real arrays, integral or real dynamic arrays and queues, assignment patterns (`'{...}`), and conditional (`? :`) expressions over them. |
| **Crosses (19.6)** | `&&` and `\|\|` that alternate through more than 32 levels of parentheses; an `intersect` list that includes [values tested at sample time](#deviations-standard-code) |
| **Options (19.7, 19.7.1)** | `type_option.strobe` read in a procedure; `type_option.strobe = 1` on spawned covergroup samplers (embedded class covergroups, package/compilation-unit clocked covergroups, or dynamically constructed clocked instances); a member assigned with `<=` or read in the select of a place that an increment or a compound assignment writes (`arr[c.cp.option.weight]++`); `option` or `type_option` used as a whole structure |
| **Sampling (19.3, 19.8.1)** | Clocked instances cannot be constructed from package or compilation-unit initializers. Class-embedded, package and compilation-unit clocked instances cannot be constructed from `always_comb`, `always_latch`, `always_ff`, continuous assignments or `final`, including through calls. Interface clocked instances cannot be constructed by functions called through interface ports. No embedded-group events or `iff` on value members reached through handle properties, events naming group arguments, block events, clocked sampling under [`Simulator`](#celox-execution-model), or `sample()` in sequence match items. |
| **Arguments (19.3, 19.8.1)** | Group `ref` arguments require a module, interface or program declaration initializer, including in generate blocks. The instance variable cannot be reassigned or sampled through an alias. A `ref` actual must be explicit and integral or a fixed integral array. Hierarchical names, nonstatic class properties, members other than those of unpacked struct variables, variable indices and dynamic-container elements are unsupported. No unpacked input arguments. Inputs read at sample time must be integral, `real`, `shortreal`, strings, or class handles. |
| **Construction (19.4)** | Constructing an embedded covergroup through another handle in the parent class constructor (`other.cg = new;`) |
| **Type names (20.6.1)** | `$typename` of a covergroup type, of a variable of one, or of an array or structure that holds one (20.6.1 has no rule for the name) |
| **Results (19.9)** | Assertion coverage, including immediate `cover`, and clause 40 code coverage |

### I/O, formatting, and system tasks {#formatted-output-to-strings}

Runtime I/O (`$fopen`, file `$display`/`$write`, `$system`, plusargs, `$sformatf` family, etc.) requires a timed `Simulation` process — calls from combinational processes and continuous assignments are rejected. `$system` is unsupported on WebAssembly hosts. For `$readmemh` and `$readmemb`, see [Memory files](#memory-files).

| Feature | Not supported |
| --- | --- |
| **`$strobe` / `$fstrobe` (21.2.2, 21.3.2)** | Calls in subroutines and arguments that read static variables local to procedural blocks |
| **`$monitor` / `$fmonitor` (21.2.3, 21.3.2)** | Expressions combining a time query with a variable, such as `$time + v`, and the `$strobe` restrictions above |
| **`$fopen`, `$fdisplay`/`$fwrite`, `$writememh`/`$writememb`** | Non-UTF-8 file names or modes; `$writememh`/`$writememb` on dynamic or associative arrays |
| **`$fgets` (21.3.4.2)** | Class properties or dynamic containers as destinations |
| **`$ferror` (21.3.7)** | Class properties or dynamic containers as destinations. Packed buffers must be at least 640 bits wide. |
| **Unformatted binary output (21.2.1.1)** | Unpacked structs and unions |
| **`%p` formatted output (21.2.1.6)** | Enum values returned by function calls (or calls with effects) or popped from queues; packed unions; packed structs returned by a function call or computed by a side-effecting call; packed arrays of enums; fixed-size unpacked arrays; structs with dynamic-container members; aggregate function results; containers with elements > 64 bits, other aggregates, or packed-enum/class-handle keys *(for run-time format `%p`, see [Deviations affecting standard-conforming code](#deviations-standard-code))* |
| **`$test$plusargs` / `$value$plusargs`** | Non-`%s` conversions into a `string` destination |
| **Time queries, `$timeformat`, and `%t`** | `%t` of a `string` value; `$timeunit`/`$timeprecision`/`$printtimescale` on selected instance array elements or generate paths. `$timeformat` precision and field width are limited to 4096. See [Time and precision](#time-and-precision). |

## Narrow limitations in otherwise supported features {#narrow-limitations}

- **Set membership (11.4.13, 12.5.4)** expands at most 65,536 elements per fixed array in `inside` expressions and `case … inside` items.

- **Enumeration ranges (6.19.2)** generate up to 65,536 members per range. Counts must be positive, and both endpoints of a range must be known, nonnegative integral numbers. Suffixes can exceed 64 bits. An explicit value initializes the first generated member. Subsequent values increase by one, even when the suffixes decrease.
- **Design structure:**
  - Non-ANSI port expressions such as `module m({a, b}, c[3:0], .p(d))` ([#1953](https://github.com/celox-sim/celox/issues/1953)); plain non-ANSI ports (a header of port names with body declarations) are supported.
  - Implicit nets declared by port connections of an instance inside a generate block (6.10): an input connection reading one is rejected, and one driven only by outputs becomes a net of the module rather than of the block.
  - Module instance arrays require one dimension. Negative indices are valid in hierarchical names and DPI scope names.
  - Package nets ([#1146](https://github.com/celox-sim/celox/issues/1146)); a package variable cannot be a clock or reset.
  - Wildcard imports (26.3): a module, interface, program, or package scope, a generate block, and a procedural block each bind a name once for their whole body (`export p::x;` binds it in the package), not per reference. References covered by one binding that denote different declarations at their positions are rejected ([#4646](https://github.com/celox-sim/celox/issues/4646)); a name that an earlier reference imported through a wildcard import stays bound to that declaration after a later wildcard import that also declares it, as the standard specifies.
- **Types and expressions:**
  - Constant out-of-range part-selects of structure members, and continuous assignments to out-of-range part-selects of array elements or inner packed dimensions ([#88](https://github.com/celox-sim/celox/issues/88)).
  - With an input port `data_in`, Celox accepts `var type(data_in) copy;` in an `initial` block but rejects it at module scope (6.23). In a generate block, Celox rejects `var type(word) copy;` when `word` is a variable declared earlier in that block.
  - `$typename` <a id="type-names"></a> (20.6.1): rejects types without one exact spelling instead of inventing system-generated names — anonymous enumerations, structs, and unions, soft and tagged unions, unpacked structures with unpacked array members, packed arrays of enumerations or of signed typedefs, classes with non-integral value parameters, and operands other than names, data types and calls with a declared result type (such as `$typename(a + b)`). Virtual interface types (unspecified in 20.6.1) are written as declared (`virtual bus_if`, `virtual bus_if.mp`, `virtual bus_if#(8, 4)`).
  - Unpacked array parameters hold their value from simulation start. In constant expressions, element selects support 1D arrays of packed integral values, including X/Z bits. Their packed dimensions can be selected unless the element is a packed array of a signed named type. Whole unpacked arrays cannot be used as constants.
- **Processes and subroutines:**
  - Package and `$unit` timed tasks with `static` arguments.
  - Loops: procedural loops unroll at most 10,000 iterations; combinational loops with a run-time trip count must be counted `for` loops; loop-generate constructs within one module are rejected past 1,000,000 iterations in all; recursive constant-function expansion in generate constructs is rejected.
  - Named subroutine arguments: calls whose selection indices have procedural effects, and method defaults using the receiver in an `always_comb` or `assign` call when the receiver or an earlier argument reading the object has effects.

### Coverage limits {#coverage}

| Resource | Celox limit |
| --- | --- |
| Bins per coverpoint | 1,048,576 |
| Transition sequences | 65,536 states per coverpoint, 1,048,576 sequences per `name[]` declaration and 2^18 active continuations per coverpoint |
| Crosses | 2^128 − 1 products and 1,048,576 distinguishable product classes per cross |
| Work to prune empty transitions, classify cross products or merge automatic cross bins | 2^26 steps per operation |

See [unsupported forms](#covergroups) and [reading reports](./systemverilog#coverage).

## Intentional deviations {#intentional-deviations}

### Deviations affecting standard-conforming code {#deviations-standard-code}

These accepted IEEE 1800-2023 constructs deliberately behave differently from the standard. Portable code should avoid relying on them:

- **Program continuous assignments do not run in the Reactive region.**
  Continuous assignments in a program are evaluated with the design's
  combinational logic, and design logic that a program writes settles while
  the reactive region set runs, so a program resuming after `#0` reads the
  new values. IEEE 1800-2023 4.5 evaluates them only once the reactive
  region set is empty. Icarus, Verilator, and xezim behave as Celox does.
- **Procedural `assign` override timing on indirect writes.** While a
  procedural `assign` is active, a write to its variable other than by a
  plain assignment statement (an output argument, a concatenation target, a
  delayed nonblocking assignment, or a hierarchical name in another module)
  is overridden in the time step it happens rather than suppressed, so a
  process waiting on the variable can observe the written value.
- **Run-time `%p` format strings simplify non-string values.** When a `%p`
  conversion comes from a format string evaluated at run time rather than a
  compile-time literal, Celox prints `string` values in quotes and any other
  value as `%0d`.
- **Clocked covergroups (19.3).** Even with `type_option.strobe = 0`,
  several events before the sampler runs can produce one sample.
  In `clk = 1; d = 5;` a rising-edge sample may see the new `d`.
  Process-based sampling can miss events before the first wait, including
  at time zero or just after construction. Reassigning `h` while waiting
  for `@(h.e)` leaves the sampler on the old object until its event fires.
- **Explicit X and Z (19.5.4, 19.5.7).** For a single value with X or Z
  bits in an ordinary bin on a four-state coverpoint, Celox follows
  19.5.4 and matches the exact bit pattern.
- **Large bins (19.5).** Celox tests wildcards spanning more than 65,536
  ranges and single-bin `with` filters over more than 1,048,576 constant
  values at sample time. Exclusions or filters can leave an empty bin in
  the coverage denominator.
- **`$exit` outside a program warns.** A `$exit` call from anywhere other
  than a program thread is ignored, as 24.7 specifies, and Celox also
  reports a compilation warning (`exit_outside_program` in
  [`[diagnostics]`](./celox-toml.md#diagnostics)), including for calls in
  unused function declarations.
- **UVM DPI functions are built in.** Celox recognizes imports by their
  C name and UVM prototype. See [DPI-C imports](#dpi-c-imports).
- **Opt-in compatibility modes.** Options in
  [`[compatibility]`](./celox-toml.md#compatibility) (such as
  `legacy_empty_reductions` and `shared_always_temporary`) preserve standard
  IEEE 1800-2023 semantics by default and deviate only when explicitly enabled.

### Permissive acceptance of non-standard code {#deviations-nonstandard-code}

Celox intentionally accepts the following non-standard constructs and compatibility extensions. Portable code should avoid relying on them.

**Warn by default, rejected in strict mode (`strict = true` / `--strict` / `.strict(true)`):**

- **A missing `static` keyword on initialized locals (6.21).** IEEE
  1800-2023 6.21 requires an explicit `static` when a static variable's
  declaration specifies an initializer. Celox also accepts the declaration
  without `static` with a constant initializer in any procedure, and with a
  run-time initializer in a procedure that runs once (such as `initial`),
  reporting an `implicit_static_initializer` warning (`warn` by default,
  `error` in strict mode). In an `always` procedure, a run-time initializer
  without `static` or `automatic` is rejected.
- **Semicolons after an `` `include `` filename (22.4).** IEEE 1800-2023 22.4
  allows only white space or a comment on the line of an `` `include ``
  directive after its filename. Celox ignores semicolons there
  (`` `include "uvm_macros.svh"; ``), as other simulators do, and reports an
  `include_trailing_semicolon` warning (`warn` by default, `error` in strict
  mode). Any other text after the filename is rejected.
- **Default time scales when explicit time scales are mixed (3.14.2.3).**
  Instead of rejecting designs where only some elements specify or inherit a
  time scale, Celox reports a `mixed_timescale` warning (`error` in strict
  mode) naming those elements and assigns them 1 ns / 1 ps, as other
  simulators do.
- **Other warn-by-default compatibility diagnostics.** Duplicate module
  declarations (`duplicate_module`), `$size` on fixed-size interface arrays
  (`interface_array_query`), `bus.WIDTH` parameter shorthand on interface
  arrays (`interface_array_parameter`), constant unpacked-array `input` port
  defaults (`unpacked_port_default`, 23.2.2.4), and memories shared between
  `always_ff` and another edge process (`multiple_always_ff_drivers`) warn by
  default and are rejected in strict mode; see
  [`[diagnostics]`](./celox-toml.md#diagnostics) (alongside `inferred_latch`).

- **Packed values and unbased fills assigned to fixed-size unpacked arrays
  (7.6).** With `packed_to_unpacked_assignment` at `warn` (the default) or
  `allow`, Celox copies an exact-width packed value bit for bit or fills every
  element with an unbased unsized literal such as `'0`. Strict mode rejects
  these assignments and equivalent module port connections (10.8) by
  default. Use an explicit cast to the array type or an assignment pattern
  such as `'{default: '0}`.
- **Procedural `force` and `release` on variable selects and unpacked array
  elements (10.6.2).** `nonstandard_force_target` warns by default and becomes
  an error in strict mode for constant bit/part-selects or members of variables
  and constant-indexed elements (or selections of those elements) of fixed-size
  unpacked arrays of packed integrals. Forcing an array element can also emit
  the `forced_array` diagnostic about the size of the force controls.
- **Vendor alias `$psprintf` (21.3.3).** Celox interprets it as `$sformatf`
  and emits `psprintf_alias` by default. Strict mode rejects the alias by
  default.
- **Vendor query `$get_initial_random_seed`.** Returns the seed of the
  initialization RNG (18.14.1) without advancing the random stream.
  `initial_random_seed_query` warns by default and becomes an error in strict mode.

## Implementation-defined and unspecified behavior {#semantics-worth-knowing}

Where IEEE 1800-2023 leaves a choice to the implementation, or declares an
order unspecified or nondeterministic, Celox chooses as follows.
Portable code must not depend on these choices.

### Constant widths {#constant-widths}

IEEE 1800-2023 lets an implementation limit the width of a vector to no
less than 65,536 bits (6.9.1, 7.4.1). A constant value, such as a parameter,
the concatenation that gives it or a part-select of it, may have up to
1,048,576 bits. A replication, a constant built bit by bit, and a value inside
a constant function call may have up to 65,536 bits. A wider constant is
rejected before it is built.

### Event scheduling {#timing-semantics}

Clause 4.7 permits either order in the cases below; Celox is deterministic:

- Continuous assignments, combinational processes, and event expressions
  see a timed process's writes when that process reaches a timing control
  or ends. After `b = 1; a = 1;`, `a ^ b` has not changed, and a pulse
  `a = 1; a = 0;` wakes `@(a)` but not `@(a ^ b)`; write `#0` between the
  writes to make the pulse visible to an expression wait. Compound waits
  on fork-shared automatic locals instead observe each supported blocking
  assignment and statement-call copy-out.
- A wait such as `@(posedge vif.pulse)` observes the member of the
  interface selected at each blocking assignment (9.4.2, 25.9). A pulse
  on another instance does not count if the handle selects that instance
  after the pulse. Changing the handle can itself produce an edge.
- A waiter sees every value one evaluation of `always_comb`, `always @*`,
  or an edge-triggered process writes, including one a later write
  overwrites (4.3, 9.4.2). Through a child instance's output port — a
  continuous assignment (23.3.3) — a waiter in the parent sees only the
  settled value.
- An `expr iff condition` item (9.4.2.3) is judged at each write of `expr`
  when both are variables, so in one process `clk = 1; en = 0;` is an event
  and `en = 0; clk = 1;` is none. When `expr` or the condition is a general
  expression or a net, or `expr` is written by a flip-flop domain
  ([#1830](https://github.com/celox-sim/celox/issues/1830)), the condition
  is judged when the occurrence is detected, after combinational logic
  settles.
- A `wait` condition reading class properties is re-checked after any store
  of a property it reads — through any handle and after every `randomize()`
  call — including stores of the same property of another object or of the
  value already held, so it may be checked more often than the minimum
  (9.4.3).
- With an asynchronous reset, a `$past` history tick is a run in which the
  clock has left the level it had before the time slot; a clock that
  returns to that level within the slot does not move the history.
  Multiple clocking-event transitions within one time step are undefined in
  concurrent assertions (16.5).

### Time and precision {#time-and-precision}

- The implementation default time scale is 1 ns / 1 ps. A `Simulation`
  counts time in the design's global time precision (3.14.3), 1 ps by
  default, so `%t` reports picoseconds in a design without time scales.
- `$timeformat` (20.4.3) sets the units, decimal places, suffix and
  minimum field width of the `%t` conversions after it, in every output and
  in `$sformatf`; the time rounds half away from zero, and the width of a
  conversion such as `%0t` replaces the minimum field width. A suffix can be a string or a packed integral expression of up to
  32 significant bytes. The call captures its value. Leading zero bytes in
  packed values are padding. String literals retain their NUL characters. An `always_comb`,
  `always_latch` or `always @*` that calls it, also through a subroutine,
  runs as a process: once at time zero (except `always @*`), then after
  each change of what it reads. A units number outside 2 to -15 or a negative
  precision or field width computed at run time ends the simulation with an
  error, as a constant one fails the analysis; Celox prints at most 4,096
  decimal places and pads to at most 4,096 characters, and a larger
  precision or field width is an error.
- A class or subroutine declared in the compilation unit (`$unit`) uses
  the compilation unit's time unit and precision. A `` `timescale ``
  directive does not set those (3.14.2.3), so they are the default 1 ns /
  1 ps unless `$unit` declares `timeunit`/`timeprecision`. Verilator
  applies the last `` `timescale `` instead. For portable code, declare
  `timeunit` in `$unit`. A precision finer than the global precision
  rounds to whole simulation steps.
- `final` procedures run sequentially in a deterministic but unspecified
  order. Relative order of package and module variable initializers that
  call constructors or functions is likewise unspecified (6.8, 10.5); do
  not rely on it.

### Random numbers {#random-numbers}

- `$urandom` uses a deterministic 32-bit linear congruential generator
  (18.13.1, 18.14); its default seed and sequence are
  implementation-defined and need not match other simulators. `$random`
  and the `$dist_*` functions follow Annex N, so their sequences match
  other implementations of that annex. The random-state strings of
  `process` and of class objects (`get_randstate`, 18.13.4) are opaque and
  specific to Celox; `set_randstate` (18.13.5) accepts only a string that
  `get_randstate` returned and otherwise ends the simulation with an error.
- In combinational procedures, random draws occur when the process
  activates; repeated evaluation with unchanged inputs does not advance
  the stream.
- Constrained class `randomize()` uses [Aplite](./aplite) with the object's
  pseudorandom stream. For ordinary constraints, each legal tuple of selected
  properties is equally likely given independent uniform random words.
  `solve before`, `dist` and `randc` apply their own sampling policies.
  Selected properties update together. Proved infeasibility returns `0`,
  preserves the properties and skips the post-hook (18.6.3). Resource
  exhaustion is a runtime error.
- Soft constraints (18.5.13) are tried from the highest priority down
  (18.5.13.1): each is kept when the hard constraints and the soft ones
  kept before it allow it, and is otherwise discarded; a `disable soft`
  discards the lower soft constraints that name its variable (18.5.13.2).
  The search for each keeps the seed, so the choice is reproducible. A
  soft `dist` constrains its operand to its items of nonzero weight; while
  it is kept, its weights shape the choice as those of a hard one do
  (18.5.3), and a discarded one has no effect on it.
- A 4-state `rand` property takes a 2-state value. The X and Z bits of a
  4-state state property, of the value of a function a constraint calls
  whose type is 4-state, and of a 4-state caller-scope input of inline
  constraints or of `std::randomize() with`, follow the 4-state semantics
  of each operation (11.4): a constraint or guard whose truth they decide
  ends the simulation with an error (18.3), one they do not decide, as
  through a mask, a select or an `&&` a known 0 decides, takes its value,
  and such a guard is evaluated before solving (18.5.13). Where the truth
  also depends on random variables, the solution found decides whether
  they reach it.
- `solve before` (18.5.9) preserves the set of legal solutions. For example,
  with `solve a before b;` and no other random variables, Celox first samples uniformly from the values
  of `a` that allow a solution, then fixes `a` and samples `b` from the
  remaining choices. Celox reports an ordering cycle at run time if it
  remains after removing variables fixed by the constraints.
- A function a constraint calls (18.5.11) runs as any call of it does,
  the override of the object's class included, after the random variables
  in its arguments are solved by the constraints that name only them; its
  value is state to the other constraints, so they can leave the call no
  solution, and a random variable it reads that is no argument has its
  value before the call.
- `randsequence` (18.17): a production of several rules picks one by their
  weights, 1 unless given, from the thread's random number generator
  (18.14.2). `rand join` interleaves its productions' items at random from
  the same generator; 18.17.5 gives the bias no formula, so Celox evaluates
  it once and, at each step, with probability |2 × bias − 1| advances a
  production with the fewest items left (bias below 0.5) or the most (above
  0.5), and otherwise any production with items left, each as likely (0.5
  prefers no length; 0.0 and 1.0 always prefer the shortest and longest).
- Array `shuffle` draws from the calling process's random stream.

### Host-dependent results

- `$ferror` codes and wording are host dependent; Celox also exposes a
  failed `$fopen`'s details through FD 0.
- `$system` returns the C `system()` value, including the host platform's
  exit-status encoding (20.17.1). Relative file paths use the host
  process's working directory.
- `$fgets` with no bytes read leaves the destination unchanged; 21.3.4.2
  specifies the returned count but not that destination value.

## Celox execution model {#celox-execution-model}

These choices belong to Celox's API, not to SystemVerilog; they decide
which designs need the timed `Simulation` API and what the host can observe.

- **`Simulator` runs no processes.** Constant initialization applies to
  both APIs. `final` procedures, `initial` blocks that read design state or
  call system tasks, processes with timing controls, and `always` blocks
  whose sensitivity list is neither `@*` nor exactly the variables the
  statement reads run as processes and need `Simulation`. Building a
  `Simulator` for such a design fails with
  `SimulatorErrorKind::ProcessRequiresSimulation`, naming the first process
  and its source location. An `always` whose list (or part-selects) covers
  exactly what the statement reads, with no timing control, nonblocking
  assignment, subroutine or system task call, self-read, or repeated store,
  simulates like `always @*` in both APIs; so does a flip-flop-shaped
  edge-sensitive `always`. `Simulator::tick` drives the rising edge of its
  event only; a `Simulation` runs every edge. A `Simulator` call is one
  time slot for `$sampled` and deferred assertions, and `$time` returns 0.
- **Covergroups.** Use `Simulation` for declaration initializers such as
  `cg c = new;` and for clocked sampling. In `Simulator`, construct the
  instance and call `sample()` in a clocked procedure. The browser build
  (WASI) cannot run covergroups. Checkpoints restore coverage, loaded
  databases and the output path. After the first instance is constructed,
  saving or loading a state file fails with `StateError::Coverage`.
- **Host clocks.** `Simulation::add_clock` and `Simulation::schedule` move
  an event signal: a clock or asynchronous reset of an edge-sensitive
  `always`, or a one-bit input of a top-level module that a process waits
  for. A process waits for the input its event control names
  (`@(posedge clk)`, `@(clk)`) or its `wait` condition reads: in the top
  module itself, by a hierarchical name, or through port connections and
  continuous assignments that copy the whole signal unchanged. For any other
  signal `schedule` returns `NotAnEvent` and `add_clock` does nothing: an
  input read only as data, an `iff` condition, a multi-bit input, and the
  operands of an event expression such as `@(posedge (clk & en))` are driven
  with `modify` between the runs. With several top-level modules,
  `named_events()` names the events of each top from it (`hdl_top.clk`), and
  `add_clock_by_id` and `schedule_by_id` move them. An event signal cannot
  be forced from the host: `force_signals` rejects a waited input as it
  rejects a clock. A clock on a waited input that another event is computed
  from (a gated clock, an inverted reset) is not compiled into the
  scheduler's time slots, so each of its edges is a step of the host.
- **Termination.** <a id="final-procedures"></a> A `final` procedure follows
  the statement rules for functions (9.2.3). Its own thread cannot use
  timing controls or call user tasks. It cannot call a function that
  schedules an event that can only become active after the function
  returns (13.4.4).
  `final` procedures run once on `$finish`, `$fatal`, or an
  explicit `Simulation::finish()`; an idle `step()` or the end of
  `run_until()` does not terminate the reusable Rust simulation. No
  scheduled events run afterwards, so a nonblocking assignment made
  directly in a `final` procedure never applies its queued update, and
  detached `fork … join_none` children declared in a `final` procedure are
  initialized but never start. `$stop` in an `initial` block suspends the
  simulation (`is_stopped()` is set and the next call continues); in an
  `always` process it is reported as `RuntimeEvent::Stop`, as `$finish` is
  `RuntimeEvent::Finish`. Batch hosts without an interactive mode, such as
  the VPI host, end the run at `$stop`. A checkpoint cannot be taken while
  suspended (`CheckpointError::Stopped`).
- **Reports.** `$info`, `$warning`, `$error`, and `$fatal` — including the
  default `$error` of an assertion without a fail action — are delivered to
  the host as `RuntimeEvent::Report` with severity, message, file, line,
  scope, and simulation time. Only `$error` and `$fatal` fail a `celox`
  run; `$fatal` also ends the simulation.
- **Top-level modules.** A simulation runs the top module it names. A design
  with several top-level modules (23.3.1), such as a testbench's `hdl_top` and
  `hvl_top`, runs them together when Rust's `SimulatorBuilder::tops` or a
  repeated `celox run --top` names them, each as an instance of its own name
  under `$root`, with its ports unconnected. Hierarchical names, `%m`,
  waveform scopes and the VPI and reflection hierarchy then start at a top
  (`hdl_top.dut`, `$root.hdl_top.dut`): each top is a root scope, as
  `vpi_iterate(vpiModule, NULL)` returns them. Signals are named from a top,
  as `signal("hdl_top.clk")` or `child_signal(&[("hdl_top", 0)], "clk")`,
  and so are forced and live signals. The design's tops are the selected
  modules: `PreserveTopPorts` keeps the ports of each, `named_signals()`
  names each top's signals from it (`hdl_top.clk`), `named_hierarchies()`
  gives each top's hierarchy, and `named_hierarchy()` is `$root` with the
  tops as its children. Several tops require SystemVerilog sources only and
  take no parameter overrides.
- **Observable names.** Interfaces are expanded into the modules that use
  them: a member `m` of interface instance `h` becomes the signal `h$m`, an
  interface port at the top becomes ports such as `bus$data`, and a module
  with a generic `interface` port is copied per connected interface as
  `M$I`. Instance array elements are addressed by their declared index
  (`dut.u[3]`, `child_signal(&[("u", 3)], "y")`). A package variable is
  named `p::v` and a compilation-unit variable `$unit::v` in
  `sim.signal(…)`. When several compilation units own variables, use
  `$unit[i]::v` in the host API, where `i` is the zero-based index of
  the source file. In SV each file still uses `$unit::v` for its own
  variable. Hierarchical names can address signals, including
  `string` variables, in both SystemVerilog code and the host API.
- **Heap and checkpoints.** Strings, class objects, containers, and the
  objects `process::self()` returns live in a heap collected between time
  slots and after each `tick`; a `string`, class handle, `process` handle,
  or virtual interface is stored like a 32-bit integer. A process that
  ended keeps its status for as long as a `process` handle names it, and
  its storage is reused once the heap has collected every such handle.
  Core checkpoints (`checkpoint()` / `restore()`) preserve
  heap objects, fork children, process handles, random streams, pending
  strobe/monitor state, and deferred assertion queues. Portable state
  files are narrower: saving fails while any variable holds a class
  object, semaphore, mailbox, or exposed `process` handle, while a process
  waits for a named event or a current-slot trigger is still visible to
  `triggered`, while strobe output is pending, and for designs with file
  I/O, source VCD controls, or monitor tasks. Non-null class objects or
  dynamic containers, and nonempty string/object values in pending NBA
  writes, host writes, or event-wait baselines, likewise require a core
  checkpoint. Native images and serialized checkpoints from earlier heap
  or container layouts must be regenerated.
- **Loop progress.** A run-time loop in `always_ff` that stops making
  progress reports a runtime error naming its loop variable.
- **Memory files.** <a id="memory-files"></a> `$readmemh` and `$readmemb`
  read their file when they execute (21.4), never when the design is
  compiled, so compiled code, a JIT cache, and native images see the file
  as it is then. A load in an `initial` block that neither waits nor reads
  design state before it runs when each `Simulator` or `Simulation`
  instance is created, in both APIs; any other load runs at its statement,
  in `always_ff` at every activation and in `always_comb` whenever the
  block runs. A relative name is looked up in the working directory of the
  simulating process. The word-count warning and the errors of a load are
  `RuntimeEvent::Report`s; an error terminates the load, keeping the words
  loaded before it, and the simulation continues. An `initial` block that
  reads loaded words afterwards runs as a process. For the inferred-latch
  check of `always_comb`, a load assigns all the words it may load.
  An associative array is loaded when its indices are integral values of
  at most 64 bits and its elements packed values of at most 64 bits (21.4.1),
  always at its statement: each word creates or replaces the element of
  its address, which is the index's bit pattern (`@fffffffe` is the `int`
  index -2, as in Verilator). Without addresses in the call, a file address
  may name any index; an address or word that is no member of an
  enumerated index or element type is an error. An index that selects the
  array, as in `banks[i++]`, must have no effect. Dynamic arrays and queues
  of packed integral words up to 64 bits are loaded within their current size.
  Fixed-size array properties of classes use their declared indices.
  For fixed unpacked arrays of enumerated words, a value outside the resolved
  set of enum members terminates the load at that word (21.4.2). The check
  compares the full element width and distinguishes X and Z in four-state members.

## Mixing Veryl and SystemVerilog {#mixed-language}

Mixed designs are a Celox feature, not part of the standard.
`Simulator::from_mixed_sources` (or
`Simulation::from_sources(veryl).with_sv_sources(sv)`) combines both source
lists. Veryl instantiates an SV module with `$sv::Module`; SV refers to a
Veryl module or interface by its emitted name (`prj_Module`, or `Module`
with `omit_project_prefix`; the project is `prj` without a `Veryl.toml`).

| Aspect | Supported across boundary | Not supported across boundary |
| --- | --- | --- |
| **Interfaces and functions** | Interfaces and `input` / `output` modports crossing in both directions | Cross-language interface function calls; function `import` / `export` modports; interface header functions with statement bodies the contract cannot express (such as loops), header-dependent formal or return widths, declaration casts whose target size depends on interface parameters, and constant functions that cannot be lowered symbolically *(these remain available within a single language)* |

## DPI-C imports {#dpi-c-imports}

See [DPI-C imports and callbacks](./systemverilog-dpi) for the
[supported types and call sites](./systemverilog-dpi#signatures),
[callback scopes](./systemverilog-dpi#callbacks) and
[array layout](./systemverilog-dpi#array-layout).

- Celox resolves imports by C name when building a simulation. The host
  must supply functions with matching signatures.
- Celox uses the host C compiler for floating-point signatures and for
  functions with more than 16 arguments. Precompiled libraries that use
  the array API on Linux also require `cc`.
- Keep a suspended C task on the same host thread. While an import waits
  for an exported task, checkpoint and state-file operations fail with
  `CheckpointError::ExternalSystemTasks`. Checkpoints exclude C globals.
- With a prepared native DPI-C instance, differential runs execute the
  primary simulation alone. See `scheduler_stats().unchecked`.

## SystemVerilog emitted by Veryl {#systemverilog-emitted-by-veryl}

The Veryl conformance suite also runs against the SystemVerilog that Veryl
emits. The cases that remain excluded are:

- Veryl emits invalid SystemVerilog for an array literal that mixes
  positional items with `default:` (`'{a, default: b}`).
- Designs that opt into Veryl function calls with output arguments or side
  effects in `always_ff` have no SystemVerilog equivalent and are not
  emitted.
- Testbench modules (`initial` blocks with clocking and `$finish`
  scheduling, hierarchical assignments) are not emitted as simulatable
  SystemVerilog modules.
