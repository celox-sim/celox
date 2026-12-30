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

Celox rejects pulse style and cancellation declarations in `specify` blocks
(30.7.4) at compile time. These are `pulsestyle_onevent`, `pulsestyle_ondetect`,
`showcancelled` and `noshowcancelled`.
Module path pulse limits have [partial support](#partial-support).

## Partially supported features {#partial-support}

| Feature | Supported | Not supported |
| --- | --- | --- |
| Checker instantiation (17.3) | Module items that instantiate a checker declared at compilation-unit or module scope | Instantiations in procedural code |
| Module path pulse limits (30.7.1) | In a `specify` block, `specparam PATHPULSE$ = (2)` rejects pulses narrower than two time units and preserves the path delay. `PATHPULSE$a$y` overrides the module default for the path from `a` to `y`. In a multiple path declaration the first input and output select the limit for all pairs | Separate reject and error limits, limits longer than the path delay, paths without one fixed delay and limit per output, vector outputs, edge-sensitive paths and SDF annotation |
| System timing checks (31) | `$setup`, `$hold`, `$recovery` and `$removal` in `specify` blocks, subject to the [timing restrictions](#ports-and-gates) | Other checks, including `$setuphold` and `$recrem` |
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
| **Member initial values (7.2.2)** | Typedef member initializers that depend on a real parameter. Initializers on enum, array, container or other nonnumeric members. Whole nested-struct member initializers. Scalar struct ports and mailbox elements with member initializers. |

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
As an extension, Celox accepts unpacked structures that it can store as queue elements.

### Classes {#classes}

| Aspect | Not supported |
| --- | --- |
| **Parameters and specializations (8.25)** | Anonymous enum, struct, or union types as value or type parameters; named 4-state or `string` constants of a module or package as class parameter values; module-local classes as type arguments to package-class specializations |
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
| **Crosses (19.6)** | `&&` and `\|\|` that alternate through more than 32 levels of parentheses; an `intersect` list that meets values only a sample sorts into bins (see [Coverage](#coverage)) |
| **Options (19.7, 19.7.1)** | `type_option.strobe` read in a procedure; `type_option.strobe = 1` on spawned covergroup samplers (embedded class covergroups, package/compilation-unit clocked covergroups, or dynamically constructed clocked instances); a member assigned with `<=` or read in the select of a place that an increment or a compound assignment writes (`arr[c.cp.option.weight]++`); `option` or `type_option` used as a whole structure |
| **Sampling (19.3, 19.8.1)** | Clocked instances cannot be constructed from package or compilation-unit initializers. Class-embedded, package and compilation-unit clocked instances cannot be constructed from `always_comb`, `always_latch`, `always_ff`, continuous assignments or `final`, including through calls. Interface clocked instances cannot be constructed by functions called through interface ports. No embedded-group events or `iff` on value members reached through handle properties, events naming group arguments, block events, clocked sampling under [`Simulator`](#celox-execution-model), or `sample()` in sequence match items. |
| **Arguments (19.3, 19.8.1)** | Group `ref` arguments require a module, interface or program declaration initializer, including in generate blocks. The instance variable cannot be reassigned or sampled through an alias. A `ref` actual must be explicit and integral or a fixed integral array. Hierarchical names, nonstatic class properties, members other than those of unpacked struct variables, variable indices and dynamic-container elements are unsupported. No unpacked input arguments. Inputs read at sample time must be integral, `real`, `shortreal`, strings, or class handles. |
| **Construction (19.3, 19.4)** | `new` with a covergroup handle as a shallow copy (8.12); an embedded covergroup assigned through another handle of the class (`other.cg = new;`) in the `new` method (outside that method the assignment is the error 19.4 makes it) |
| **Type names (20.6.1)** | `$typename` of a covergroup type, of a variable of one, or of an array or structure that holds one (20.6.1 has no rule for the name) |
| **Results (19.9)** | Assertion coverage database entries and clause 40 code coverage; covergroup coverage databases are supported (see [Coverage](#coverage)) |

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
  - Reduction operators in parameter expressions ([#456](https://github.com/celox-sim/celox/issues/456)).
  - With an input port `data_in`, Celox accepts `var type(data_in) copy;` in an `initial` block but rejects it at module scope (6.23). In a generate block, Celox rejects `var type(word) copy;` when `word` is a variable declared earlier in that block.
  - `$typename` <a id="type-names"></a> (20.6.1): rejects types without one exact spelling instead of inventing system-generated names — anonymous enumerations, structs, and unions, soft and tagged unions, unpacked structures with unpacked array members, packed arrays of enumerations or of signed typedefs, classes with non-integral value parameters, and operands other than names, data types and calls with a declared result type (such as `$typename(a + b)`). Virtual interface types (unspecified in 20.6.1) are written as declared (`virtual bus_if`, `virtual bus_if.mp`, `virtual bus_if#(8, 4)`).
  - Unpacked array parameters hold their value from simulation start. In constant expressions, element selects support 1D arrays of packed integral values, including X/Z bits. Their packed dimensions can be selected unless the element is a packed array of a signed named type. Whole unpacked arrays cannot be used as constants.
- **Processes and subroutines:**
  - Package and `$unit` timed tasks with `static` arguments.
  - Loops: procedural loops unroll at most 10,000 iterations; combinational loops with a run-time trip count must be counted `for` loops; loop-generate constructs within one module are rejected past 1,000,000 iterations in all; recursive constant-function expansion in generate constructs is rejected.
  - Named subroutine arguments: calls whose selection indices have procedural effects, and method defaults using the receiver in an `always_comb` or `assign` call when the receiver or an earlier argument reading the object has effects.
  - `%m` (21.2.1.5) in a subroutine that runs in another instance's code (a hierarchical call, a call through a virtual interface or an interface port, an override of a class of a module) names the subroutine's own instance, except in two shapes where it names the calling instance: a subroutine imported through a port of an interface without data members, and an override of a class of a module that reads no item of the module ([#4642](https://github.com/celox-sim/celox/issues/4642)).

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
- **Immediate `cover` and clause 40 coverage.** Covergroup coverage databases
  (`$set_coverage_db_name` and `$load_coverage_db`, 19.9) are supported (see
  [Coverage](#coverage)). Immediate `cover` executes its pass statement;
  assertion coverage and the code coverage of clause 40 are not collected.
- **Clocking events of covergroups.** IEEE 1800-2023 19.3 samples a
  covergroup "the instant the clocking event takes place, as if the process
  triggering the event were to call the built-in sample() method". Celox
  samples the instances that declarations construct in one of two ways. An
  event that is one `posedge` or `negedge` of a one-bit variable, with or
  without `iff`, is an edge-sensitive procedure, `always @(posedge clk)
  c.sample();`, one for all the declarations of the type (of each instance
  of the interface, for a covergroup of an interface); it runs with the
  flip-flops of the edge and sees the values before their nonblocking
  assignments, also at a clock that a flip-flop divides or that a
  nonblocking assignment toggles. Every other event (`@(s)`, `@(edge s)`, a
  list such as `@(posedge a or negedge b)`, a named event, a member read
  through a virtual interface) and every event of a program is a process
  of its own that waits for it, `initial forever begin @(event);
  c.sample(); end`. An instance of such a covergroup that any other `new`
  constructs (`initial c = new;`, a task, a class method, `cg a[2] =
  '{new, new};`) joins a list of its type, which the same edge-sensitive
  procedure walks after the declarations' instances, or one process of the
  type at any other event (and one more for the list's fifth instance on):
  no process is started for it. An instance of a covergroup embedded in a
  class, or of a covergroup declared in a package or the compilation unit,
  is sampled by a process that its construction starts, as `fork forever
  begin @(event); c.sample(); end join_none` would: it draws no seed from
  the constructing process (18.14.1) and is no child of it, so `wait
  fork`, `disable fork` and `kill()` of that process do not see it. They
  differ from 19.3 as follows:
  - Several occurrences before the sampler runs again give one sample: a
    process that makes the event occur several times without suspending
    (`clk = 1; clk = 0; clk = 1;`, `-> e; -> e;`), and, for a process
    sampler, occurrences that several processes make in one time step
    before it runs (two processes raising the terms of `@(posedge a or
    posedge b)` at the same time).
  - The sample sees a blocking write that the triggering process makes
    after the triggering write (`clk = 1; d = 5;` samples `d` as 5).
  - A process sampler misses an occurrence before it first waits: one at
    time zero by an `initial` procedure that runs before it, or by the host
    before the first `run_until`, and for an instance whose construction
    starts a process every occurrence until the process that constructs it
    suspends. An edge sampler samples those, as the flip-flops of the edge
    run then. An instance in a list is sampled at an occurrence of the time
    step it is constructed in only if its sampler runs after the
    construction: one that an `always @(posedge clk)` constructs is first
    sampled at the next edge.
  - When a virtual interface property that the event of an embedded
    covergroup reads (`@(posedge vif.clk)`) is assigned another interface
    instance, the wait that is armed already fires once more at the next
    edge of the old clock; the later ones are on the new one (9.4.2 waits on
    the new one at once). A task of the class that waits on the same event
    control does the same
    ([#4791](https://github.com/celox-sim/celox/issues/4791)); a virtual interface variable of a module is followed at once.
  - When a handle property whose named event the event names (`@(h.e)`)
    is assigned another object, the wait that is armed stays on the event
    of the object it was armed on, as a process of the source waiting on
    `@(h.e)` does and as 15.5.5.1 has it for a wait on an event variable
    that is assigned: until that event is triggered, the triggers of the
    new object's event are no samples.

  Occurrences separated by `#0` or in different delta cycles are each a
  sample, and a value that a nonblocking assignment of an edge updates is
  sampled before the update, as 19.3 has it, for both blocking and
  NBA-updated clocks (including both `posedge` and `negedge` of divided
  clocks).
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

### Coverage {#coverage}

`Simulation::coverage()` and `Simulator::coverage()` report every covergroup
type that has an instance (or type-level data loaded from a coverage database),
with its instances, their numbers of samples and the coverage `$get_coverage`
gives. Reading the report changes nothing and advances no time. In TypeScript,
both `Simulation` and `Simulator` expose `coverage()` (returning a
`CoverageReport` with camelCase field names), `coverageDatabase()`,
`saveCoverageDb()`, `loadCoverageDb()`, and `loadCoverageDatabase()`
(`Simulation` also exposes `setCoverageDbName()`; see
[Writing Tests](./writing-tests.md#coverage)).
`celox run --coverage-report FILE` writes the report as pretty-printed JSON
with the same field names when a SystemVerilog run ends; `--coverage-db FILE`
writes a portable JSON coverage database, `--load-coverage-db FILE` preloads
saved databases, and `celox coverage merge|report|diff` operates on saved
databases offline (see the [CLI guide](./cocotb#run-an-hdl-testbench-directly)).
A run that does not start writes none and leaves any existing file as it was.

- **Coverage database (19.9).** `$set_coverage_db_name(filename)` sets the
  path to which Celox saves a portable JSON coverage database (`celox::CoverageDatabase`)
  when the simulation finishes; `$load_coverage_db(filename)` reads a saved
  database and merges its type-level coverage into `$get_coverage()` and
  `cg::get_coverage()` without altering live instances' `get_inst_coverage()`.
  The same operations are available from Rust (`Simulation::coverage_database`,
  `save_coverage_db`, `load_coverage_db`, `load_coverage_database`,
  `set_coverage_db_name`, `CoverageDatabase::merge`/`diff`/`to_report`) and
  TypeScript (`mergeCoverageDatabases`, `diffCoverageDatabases`,
  `coverageDatabaseToReport`). Loaded database state and the configured
  database output path are part of checkpoints.
- **A covergroup type belongs to its elaborated scope.** Instances of a
  module, an interface or a program share the covergroup types it declares
  when each parameter has the same value of the same type (a parameter
  without a type takes the type of its value, 6.20.2), each unpacked array
  parameter the same elements, and each type parameter the same type; 6.22
  makes them types of each instance. They share them whether an instance
  takes the default of a parameter or writes the same value, and however it
  writes it. For array parameters whose elements cannot be folded as packed
  integral constants, such as arrays of unpacked structures, an
  instance that takes its default shares the type with the others that take
  it, and one that writes a pattern with those that write the same pattern.
  Elaborations with other parameters declare types of their own, which the
  report lists under one name. A covergroup of a package is
  one type of the design, and one of a compilation unit a type of its
  source file.
- **`sample()` on `null` samples nothing**, for an embedded covergroup that
  the constructor did not create (19.4) and for any other covergroup
  variable, including through arbitrary expressions such as `(cond ? a.cg : b.cg).sample()`.
  `get_coverage()` and `type_option` through a handle or static scope (`C::cg::get_coverage()`,
  `C::cg::type_option.*`, or bare `cg::...` inside a method of `C`) are those of
  the type and do not read the handle; `get_inst_coverage()`, `start()`,
  `stop()`, `set_inst_name()` and `option` on `null` are a runtime error.
  The expression that names the covergroup of an operation of the type is
  not evaluated either: in `f().get_coverage()` or `f().type_option.weight`
  `f` is not called, as a static member of a class is read without its
  object (8.9, 19.7.1).
- **Options assigned in a procedure** take the value converted to the type
  19.10 gives the member, as a variable of that type takes it (a `real` is
  rounded, x and z bits are 0), and count from then on: the hits an
  instance has are those it had, and `at_least`, `weight` or
  `merge_instances` change only how they are counted. `option.at_least` of a
  covergroup is that of each of its coverpoints and crosses that does not
  assign its own, also when a procedure assigns it after the item read it
  (Table 19-2); `weight`, `goal` and `comment` of the covergroup are not
  those of its items (19.7). `goal` changes no number and is shown in the
  report. A negative weight ends the simulation with an error ("shall be a
  non-negative integral value", Table 19-1). `set_inst_name(s)` assigns
  `option.name`, which is `<type>#<n>` until it is assigned. The options of
  the instances and of the types are part of a checkpoint.
- **`start()` and `stop()`** set whether the covergroup and each of its
  coverpoints and crosses collect, each on its own; an instance starts
  collecting. An item counts a sample where it and the covergroup collect: a
  stopped covergroup evaluates nothing of a sample, and a stopped coverpoint
  leaves its crosses without the sample, as one whose guard is false does,
  and reports no hit of its illegal bins.
- **With two arguments** `get_inst_coverage` gives the covered bins and the
  bins of the item, or of all items of the instance, and `get_coverage`
  their sums over the instances (19.8); with `type_option.merge_instances`
  `get_coverage` gives those of the union of the bins of the instances
  (19.11.3). Without `merge_instances`, these sums count the bins of every
  instance, also of one whose `option.weight` is 0, which the coverage the
  method returns leaves out (19.11.3). With `type_option.merge_instances` and
  without
  `option.get_inst_coverage`, `get_inst_coverage` gives what `get_coverage`
  does (Table 19-1); without `merge_instances` it is always the coverage of
  the instance.
- **`option.detect_overlap`** warns of each pair of overlapping value bins or
  overlapping transition bin sequences of a coverpoint with a `$warning`
  report of the `new` that constructs the instance (Table 19-1).
- **`type_option.strobe`** has no effect on a covergroup without a clocking
  event: it "only applies to the scheduling of samples triggered by a
  clocking event" (19.3). On a covergroup with a clocking event in a module,
  interface, or program, `type_option.strobe = 1` defers the clocking-event
  sample to the Postponed region so it observes the end-of-slot settled
  values (19.3, Table 19-3). Spawned covergroup samplers (embedded class
  covergroups, package/compilation-unit clocked covergroups, or dynamically
  constructed clocked instances) do not support `type_option.strobe = 1`.
- **Extended embedded covergroups (19.4.1).** A derived class in the same
  compilation unit may refine an inherited embedded covergroup with
  `covergroup cg extends ...;`. Derived options, coverpoints, and crosses
  override base ones of the same name; an overridden base coverpoint that is
  still referenced by a surviving base cross is retained at weight 0 for that
  cross. Base handles dispatch `new` and `sample()` virtually to the derived
  covergroup.
- **The instance is sampled, not the variable.** A
  declaration `cg c = new;` of a covergroup with a clocking event samples
  the instance it constructs at each occurrence of the event, whatever `c`
  holds later: `c = null` or `c = d` neither stops that nor samples another
  instance twice, and the instance is never freed. So is an instance that
  any other `new` constructs, from its construction on: assigning
  `c = new;` again samples both instances. An embedded covergroup is
  sampled until the property of its object holds another instance, which
  the `new` method of its class constructs there (19.4 allows the
  assignment in that method alone): the former instance counts no sample
  of the event from the next occurrence on. The sampler holds the instance,
  and the object of an embedded one, for the rest of the simulation. `sample()` and the other
  methods of 19.8 apply to such an instance as to any ("These methods can be
  invoked procedurally at any time"): `sample()` samples it once more, and a
  stopped instance counts no sample of its event. No sample is taken before
  the first occurrence of the event, also of a change event (`@(s)`) in
  two-state simulation. In four-state simulation an assignment at time
  zero that makes a variable 0 or 1 is an edge (Table 9-2) that an edge
  sampler samples, as the flip-flops of the edge run then; a declaration
  initializer is none (10.5).
- **`ref` arguments read the variables of the declaration.** A covergroup
  with `ref` arguments (19.3 treats them as `const ref` ones) is constructed
  by declarations of a module or a program with `new` as their initializer,
  each with its own actuals: `cg a = new(bus_a), b = new(bus_b);`. Each
  sample of an instance reads the variables its actuals name then: at the
  clocking event of the covergroup, and through `sample()` on the variable
  of the declaration (`a.sample();`) in any procedure, task, function or
  method of a class of the scope, which is how a covergroup without a
  clocking event samples them (19.8). An option that reads such an argument
  reads it when `new` runs. A bin value, a bin array size, a `with` filter,
  a set expression or an `intersect` list may not read one ("Only constant
  expressions ... or non-ref arguments to the covergroup are allowed to be
  used as variables in a covergroup_expression", 19.5): that is an error. An
  actual is a variable, a `logic` variable a continuous assignment drives
  included, a static property of a class, a member of an unpacked structure
  variable, an unpacked
  array (`ref logic [3:0] bus_event[0:7]`) or an element of one at a
  constant index (in a generate loop, `bus_event[i]`); a net, a
  select of one, an expression or a constant is an error (13.5.2). As the
  samples through the variable pass the actuals of its declaration,
  nothing but the initializer may write the variable;
  `get_inst_coverage()`, `get_coverage()`, `start()`, `stop()`, the options
  and the other methods take the instance through any handle. A `ref`
  argument of `with function sample` is passed by each call of `sample()`,
  through any handle.
- **A program samples in the Reactive region set.** The instance a
  declaration of a program constructs is sampled after the nonblocking
  assignments of the design at the same event, as every process of a
  program is scheduled (24.3.1): at a rising edge it sees the values the
  flip-flops of the edge assigned. 19.3 can be read to sample where the event
  occurs instead.
- **A covergroup without items has no coverage.** `get_inst_coverage()` and
  `get_coverage()` of a covergroup that declares no coverpoint or cross are
  0, and it takes no part in `$get_coverage()`, which is 100 when no
  covergroup of the design does (19.11).
- **Bin values are compared as values of the coverpoint type (19.5.7).** A
  value the type does not have takes no part in its bin, and a range takes
  part with the values the type has. For a constant the build warns
  (`covergroup_bin_value`); for a value that an argument of the covergroup
  gives, the `new` that constructs the instance issues a `$warning` report
  with every such value of the instance, and one for
  `option.auto_bin_max` below 1, which makes one automatic bin. A range
  whose bounds differ in signedness is read in their common type, as the
  operands of a binary operator are (11.8.1): in `[-1:8'd5]` the bound -1
  is a large unsigned value, which is warned of too. An unsigned value on a
  signed coverpoint stands for the value its bits read as: `8'hFF` is -1 on
  an 8-bit signed coverpoint.
- **x and z.** A sample with an x or z bit is in no automatic bin (19.5.3).
  On a coverpoint of a 4-state type, a bin value written with x or z bits
  holds exactly the samples with those bits; on one of a 2-state type it
  takes no part, with a warning (19.5.4 and 19.5.7 differ here). A bound of
  a range with such bits drops the range. In two-state simulation no
  sample has such a bit.
- **An illegal bin hit is an error report.** A sample of a value of an
  `illegal_bins` bin whose guard holds issues a report of `$error` severity
  that names the bin, its coverpoint, its covergroup, the instance and the
  value (19.5.6); a sample that hits several such bins reports them in one.
  The simulation goes on, the sample counts in no `bins` bin, and the run
  ends as any run with an error report does. The values of an illegal bin
  are values of no other bin whether or not its guard holds, and so are
  those of `ignore_bins`: a guard on these gates the hit count of the bin
  itself, which the report shows, and that of an illegal bin its error.
- **Bins are made when an instance is constructed** (19.5.1): a bin for
  each value (`b[]`) in the order the values first appear, named
  `b[value]`; `b[N]` as 19.5.1 distributes the values, named `b[0]` to
  `b[N-1]`. The values of `ignore_bins` and `illegal_bins` are taken once
  the values are distributed, and a bin that is left without a value takes
  no part in the coverage and is not listed (19.5.5, 19.11.1). A number of
  bins `N` that is not positive is an error of the build for a constant
  and ends the simulation with an error for an argument.
- **`default` bins** count the samples that are in no bin of a declaration
  of their coverpoint, `ignore_bins` and `illegal_bins` among those: an
  ignored value is no `default` value. A sample with x or z bits that no
  bin lists with those bits is such a sample, so `illegal_bins b = default`
  reports it in four-state simulation. A `default[]` array has a bin for
  each distinct default value sampled, and a sized `default[N]` array
  allocates `N` bins populated on demand. Their names include the value,
  using a sized binary literal for x or z bits, such as `b[4'b1x0z]`.
  A coverpoint with a `default` bin of `bins` has no automatic bins, and
  where it declares no other `bins` it has no bin to cover (19.11.1).
- **Wildcard bins** (19.5.4) list the values their x, z and `?` bits stand
  for, so that ignored and illegal values are taken from them as from any
  bin. A value of more than 65,536 ranges of values (`4'b11??` is one
  range, `4'b1??1` four) is instead matched when it is sampled: what is
  counted is the same, but `ignore_bins` and `illegal_bins` take no value
  from such a bin,
  and as a value of `ignore_bins` or `illegal_bins` it leaves no bin
  without a value; the `new` of the instance warns where that can matter.
  Only one bin without a `with` filter may have such a value. A range of a
  wildcard bin whose bounds have x or z bits is the values from its lowest
  low bound to its highest high bound.
- **`with` filters** (19.5.1.1) are asked about each value of their bin
  when an instance is constructed, at most 1,048,576 values; a bin whose
  values depend on an argument and are more ends the simulation with an
  error. Before `with`, the name of a coverpoint of an enumeration stands
  for its named values, as its automatic bins do (19.5.3). What the
  expression reads beside `item` and constants, such as an argument of the
  covergroup, a string among them, or a constant of the object of an
  embedded covergroup, decides the bins with the values of the bin: an
  instance that is constructed with the values an earlier one of its type
  was constructed with takes its bins without evaluating the expression
  again (19.5.1.1 allows caching). A filter that reads an object, whose
  state those values do not tell, is evaluated by every construction: one
  that calls a method of the class of an embedded covergroup that is not
  static, which may read the constants of its object (19.5), and one with
  a handle among its operands, such as `h.ok(item)` or `f(h, item)`. Any
  other function is taken to read its arguments and global constants only,
  as 19.5 requires. The filter of one `bins` bin (no array) whose values are constants and more
  than that, such as `bins b = cp with (...)` on a coverpoint of more than
  20 bits, is evaluated for the sampled value at each sample instead. Such
  a bin always counts as a bin with values, also when the expression keeps
  none, and `ignore_bins` and `illegal_bins` take from it without regard to
  the expression.
- **Set expressions** (19.5.1.2). The elements of an array parameter
  (`localparam int S [3] = '{1, 4, 6};`, also of a package or of `real`/
  `shortreal` elements) are the values of the bin as if it listed them, and
  the build warns of those the coverpoint type has not. The elements of a
  dynamic array, a queue, a 1D fixed-size unpacked integral or real array, an
  assignment pattern (`'{...}`), or a conditional expression (`SEL ? S : T`)
  over them (including ones returned by functions or constant arrays of an
  enclosing class) are evaluated when an instance is constructed, which then
  warns. The first element is the first value: `bins b[2] = S` of four
  elements has the first two in `b[0]`.
- **Tolerance ranges** (11.4.13) accept integral, `real`, and `shortreal`
  operands. The bounds take the type of `A` and are ordered `[low:high]`.
  When `A` is integral, both `[A +/- B]` and `[A +%- B]` truncate the
  tolerance towards zero before computing `A - tol` and `A + tol`. When `A`
  is `real` or `shortreal`, the tolerance and bounds are evaluated in
  floating point.
- **Real coverpoints** (19.5, 19.5.1, 19.7.1). Coverpoints of type `real`,
  `shortreal`, and `realtime` support scalar bins, unsized bin arrays
  (`bins b[]`, split into half-open `[lo:hi)` intervals using
  `type_option.real_interval`, with the last bin closed `[lo:hi]`), fixed-size
  bin arrays (`bins b[N]`, partitioned evenly across the total span or across
  discrete values), open `$` bounds, scalar `default` bins, `ignore_bins`,
  `illegal_bins`, `option.detect_overlap`, and crossing declared real
  coverpoints (including `binsof(...) intersect {...}` and `CrossValType` /
  `CrossQueueType`). `type_option.real_interval` defaults to `1.0`, must be a
  positive finite constant `real`, is inherited from the covergroup by
  coverpoints unless overridden, and can be read procedurally. `-0.0` matches
  `+0.0`, and `NaN` matches no explicit bin (falling through to a scalar
  `default` bin if present). Per IEEE 1800-2023, real coverpoints must
  declare at least one explicit `bins` construct and disallow `default` bin
  arrays, `with` expressions, transition bins, `default sequence`, `wildcard`
  bins, and implicit real coverpoints in `cross`.
- **Transition bins** (19.5.2). A transition bin counts a sample at
  which the values its coverpoint was sampled with last match one of its
  sequences, at most once a sample and also where matches overlap; every
  sample of the coverpoint may start each sequence. Where 19.5.2 is
  silent, or where its sentences can be read more than one way, Celox
  reads it so:
  - Steps compose as the sequences of 16.9.2: the step after a goto
    repetition follows its last sample at once; samples of other values may
    come before each sample of a goto or nonconsecutive repetition, but not
    before the first sample of the transition; the sample that starts the
    step after a nonconsecutive repetition may itself be a value of the
    repetition. A trailing goto or nonconsecutive repetition matches at the
    sample that gives it its count (`b2` and `b3` of the clause's example).
  - The gap after a nonconsecutive repetition (`1 => 2 [=1:2] => 5`) ends
    with the first match of a continuation that started in it, or with a
    sample of the repetition's values, so one start and one count give one
    match: `1 2 5 5` counts once, `1 2 5 2 5` twice. This is how `b7` of the
    clause counts at the 13th sample alone.
  - `default sequence` counts a sample at which no other transition bin of
    the coverpoint counts and no sequence under way before the sample, with
    a sample of its first step, goes on. It does not count the first sample
    of the coverpoint. The ignored and illegal transitions are among the
    bins it looks at: their matches and the sequences they have under way
    keep it from counting. A matched bin whose guard is false keeps it from
    counting too, as a value of a bin whose guard is false is no `default`
    value (19.5); 19.5.2's "when none of the coverpoint's other nondefault
    sequence transition bins increments" alone would count that sample.
    A value `default` bin does not look at transition bins.
  - A guard is read at the sample a match ends with; the sequences under
    way go on whatever the guards are. A coverpoint that is not sampled,
    because its guard is false or it or its covergroup is stopped, keeps
    its sequences where they are.
  - An ignored or illegal transition removes a match of another bin when
    it matched within the samples of that match (19.5.5: `2=>3` removes
    `1=>2=>3=>4`), and a bin every sequence of values of which contains one
    has no sequence and takes no part in the coverage. This does not depend
    on guards: the guard of an ignored bin gates its own count and that of
    an illegal bin its error. Ignored and illegal values do not change
    transitions (19.5.5, 19.5.6).
  - `name[]` has a bin for each sequence of values its transitions stand
    for, over each length of a consecutive repetition range, in the order
    of the transitions, then of the lengths, then of the values with the
    first step changing fastest (the list of `sa` in 19.5.2), named
    `name[4=>5=>6]`; a sequence a declaration lists twice is one bin.
    `binsof(cp.t) intersect {...}` selects a transition bin by the values of
    its last step, an element of an array by its last value (19.6.1.1).
  - A sample with x or z bits is in a step of exactly those bits and breaks
    every other sequence, as for value bins (19.5.4).
  - A value of a step that the coverpoint type does not have takes no
    part (19.5.7), with the warning of a bin value: of the build for a
    constant, of `new` for one an argument gives. A transition with a step
    left without a value is matched by no sample and is none of its bin; a
    bin left without a transition is empty and not listed, an ignored or
    illegal one takes nothing from other bins, and an array has no bins
    for it (`bins w = (20 => 1);` on 4 bits).
  - A repetition count is a non-negative integer and the maximum of a
    range is not below its minimum (16.9.2): a constant that is not is an
    error of the build, and a negative argument count ends the simulation
    with an error at `new`. A repetition count of 0 (`[* 0]`, `[* 0:2]`,
    `[= 0:2]`, `[-> 0:2]`) represents an empty step (16.9.2.1) and is
    expanded by omitting that step when adjacent steps remain. A constant
    count above 65,535 is rejected, as no step of it fits the states of a
    coverpoint (see the limits); an argument count of 2^32 or more ends the
    simulation with an error at `new` that says the count is too large. A
    transition of one step without a repetition, or with one whose minimum
    is 0 or 1 (`(3 [* 1:2])` is "the same as" `(3), (3=>3)`), is of length
    0 and an error (19.5.2). `(e)` alone, also with `[]` or `[N]`, is a
    set expression in parentheses (19.5.1.2) unless `e` is of an integral,
    real or string type, which makes it a transition of length 0.
  - An illegal transition is reported with the values of the shortest of
    its matches (`transition 4=>5=>6`), `illegal_bins b = default sequence`
    with the value before the sample and the sampled one (`transition
    2=>3`).

  The limits: the sequences of a coverpoint have at most 65,536 states
  (`MAX_TRANSITION_STATES`; a step of a repetition up to `n` has `n + 1`,
  twice as many for a goto or nonconsecutive one), a `name[]` declaration
  lists at most 1,048,576 sequences of values, and finding the bins that
  ignored and illegal transitions empty takes at most 2^26 steps
  (`MAX_TRANSITION_WORK`): a construction beyond one of them ends the
  simulation with an error. Variable-length `name[]` declarations with
  consecutive repetition ranges (such as `bins b[] = (1, 2 => 0 [* 1:N] => 3, 4)`)
  are tracked with a compact shared state machine rather than expanding one
  linear sequence per length, keeping large ranges within
  `MAX_TRANSITION_STATES`. A sample after which the sequences of a
  coverpoint are under way in more than 2^18 ways
  (`MAX_TRANSITION_THREADS`, which only the continuations of
  nonconsecutive gaps reach) ends the simulation with an error. A
  wildcard transition value of more than 65,536 ranges of values is
  matched when it is sampled, so a coverpoint with one may have no ignored
  or illegal transition, and a `name[]` declaration may have none: a
  constant value is rejected where the covergroup is used, one that an
  argument gives ends the simulation with an error at `new`. A coverpoint
  without transition bins does no work for them.
- **Automatic bins of a signed coverpoint start at its lowest value**, and
  are named by their values: `auto[3]`, `auto[0:3]`, `auto[NAME]` for an
  enumerator. A coverpoint without a label has the name of its variable
  where its expression is that name alone (19.5). Of any other expression,
  a member of an object (`t.kind`) and a select of a variable among them,
  it is shown as `$point<n>`, with the number of the coverpoint in the
  covergroup from 1.
- **Crosses** (19.6). The coverpoint of a variable that a cross crosses
  and that is no coverpoint of the covergroup is named by the variable and
  follows the coverpoints the covergroup declares, one for each variable
  however many crosses cross it; it takes part in the coverage of the
  covergroup as they do. A cross without a label is shown as `$cross<n>`,
  with the number of the cross in the covergroup from 1. An automatic bin
  of a cross is named by its bins, `<a1,auto[3]>`. The bins of a cross are
  those of its coverpoints that take part in their coverage: a `default`,
  ignored or illegal bin and one left without a value have no cross
  products (19.6, 19.11.1).
- **A cross is sampled where each of its coverpoints counts the sample**
  in such a bin (19.6.1: "every coverage point in the cross matches its
  corresponding bin"). A coverpoint whose guard is false, or whose value is
  in no bin of it that takes part, or only in bins whose guard is false,
  leaves its crosses without the sample. A sample in two bins of a
  coverpoint is two cross products of its crosses. A cross bin counts a
  sample once however many of its cross products it is, and a cross bin
  whose guard is false counts nothing; its cross products stay those of no
  automatic bin.
- **Cross bins.** Select expressions support `!` over parenthesized
  selections (`!(binsof(a) && binsof(b))`), duplicate cross items,
  `binsof` on uncrossed coverpoints, `with (...)` and `matches` filters
  (19.6.1.2), cross set expressions (including conditional ones),
  `CrossValType` / `CrossQueueType`, and functions declared in a cross
  body (19.6.1.3, 19.6.1.4). The values of an `intersect` list are resolved
  as those of a bin of the coverpoint of its `binsof` (19.5.7), with the
  warnings of bin values: of the build for a constant, of the `new` of the
  instance for a value an argument gives. `intersect` keeps the bins that
  hold one of them after ignored and illegal values are taken from the
  bins. The cross products of `ignore_bins` and `illegal_bins` are those of
  no other bin (19.6.2, 19.6.3), and a declared `bins` bin left without a
  cross product takes no part in the coverage. A sample of an illegal cross
  product issues a report of `$error` severity that names the bin, the
  cross, the covergroup, the instance and the cross product, as an illegal
  value of a coverpoint does. With `option.cross_retain_auto_bins` 0 a
  cross that declares any bin, `ignore_bins` and `illegal_bins` among them,
  has no automatic bin (Table 19-1), so a cross with only `ignore_bins` has
  no bin and takes no part in the coverage (19.11.2).
- **Crosses are not listed product by product.** A report lists the bins
  a cross declares, its automatic bins that were sampled, then as many
  others as `option.cross_num_print_missing` requests. The report gives
  the remaining count in `omitted_bins`. A construction ends the
  simulation with an error where the bins of a cross tell more than
  1,048,576 classes of cross products apart, where a cross has more than
  2^128 cross products, and where sorting the cross products into its
  bins takes more than 2^26 steps; with `type_option.merge_instances`, a
  query of the coverage of the type does where uniting the automatic bins
  of its instances takes more than 2^26 steps (the report counts them
  however long it takes). An `intersect` list that meets values of a bin
  that only a sample sorts, those of an ignore or illegal wildcard value of
  more than 65,536 ranges or of a bin whose `with` filter is evaluated at
  each sample, is not supported: the construction ends the simulation with
  an error that says so.
- **A coverpoint has at most 1,048,576 bins.** A construction that would
  make more ends the simulation with an error, as does a sample whose
  values the heap cannot take as those of the coverpoints of its type,
  which only an error of Celox causes; such a sample is not counted.
- **Sampling calls a function of a coverpoint once.** The guards and the
  expressions of all coverpoints of a `sample()` are evaluated in the order
  of their declaration before any of them is counted, so a function among
  them may itself call `sample()`.
- **Coverage is cumulative and instances are never freed.** The samples of
  an instance stay in the coverage of its type and in the report when
  nothing refers to it any more; the report marks it as no longer live. A
  testbench that constructs a covergroup for each transaction grows the
  report by an instance each time.
- **Constructing a covergroup draws no random number**, so adding one to a
  procedure or to a class constructor leaves its random stimulus unchanged
  (18.14.1), also one with a clocking event, whose sampler takes no seed. A covergroup variable declared with an initializer in a
  module is a process of its own, as a class variable with one is, and
  takes a place in the order in which processes are seeded.
- **Coverage is part of a checkpoint and not of a state file.**
  `Simulation::restore` restores the coverage of the checkpoint;
  `save_state` and `load_state` fail with `StateError::Coverage` once a
  covergroup was constructed.
- Instances are named `<type>#<n>` in the report, numbered from 0 in the
  order of their construction within the type.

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
- **Covergroups.** A covergroup variable declared with an initializer in a
  module or program (`cg c = new;`) is constructed by a process at time
  zero, which needs `Simulation`: building a `Simulator` for such a design
  fails as for any process. Under `Simulator`, construct the covergroup in
  a clocked procedure (`always @(posedge clk) begin if (c == null) c = new;
  c.sample(); end`). A covergroup variable of a module is a handle in the
  state of the design, as a class handle is: the compiled scheduler of a
  `Simulation` then calls into the host at the end of each time slot, or
  returns to it there where it has no such call (it has one on x86-64),
  also when nothing constructs the variable. Under `Simulation`, sampling
  from clocked logic adds only the calls that sample. Under `Simulator`, a
  clock whose clocked procedures construct or sample a covergroup also
  loses the `tick` that is one run of its clock domain: as any call into
  the host from clocked logic, the call is taken for one that may read the
  clock, so each `tick` moves the clock to its active level and back, which
  each tick pays beside the calls that sample. `sample()` from
  `always_comb` or `always @*` samples at each evaluation of the procedure
  and makes the design evaluate its whole combinational logic at each
  settle instead of the part a change reaches. Earlier releases ignored
  `cg c = new;`, so such a design built as a `Simulator` and had no handle
  in its state. An instance sampled at the clocking event of its type (`cg
  c = new;` of a `covergroup cg @(posedge clk);`) needs `Simulation`, as
  its declaration is a process. At one edge of a one-bit variable it is
  sampled by an edge-sensitive procedure, which costs what `always
  @(posedge clk) c.sample();` costs, one for all the declarations of the
  type; at any other event by a process of each declaration, which costs
  what `initial forever begin @(event); c.sample(); end` costs, a kernel of
  the compiled scheduler (one that waits for a named event, or one of a
  program, runs in the runtime's loop). Each declaration adds the hidden
  handle variable that holds the instance, `%covergroup_site<n>`, which
  the signal listings and waveforms show, as they show the hidden variables
  of delayed continuous assignments. An instance of such a type that any
  other `new` constructs needs `Simulation` too and costs about what an
  instance of a declaration costs: the samplers of the type walk the list
  of the type, four hidden handle variables (`%covergroup_instance<n>_<k>`),
  a count (`%covergroup_instance_count<n>`) and a queue
  (`%covergroup_instances<n>`) for the fifth instance on, whose elements
  each sample reads with calls into the host. The list holds its instances
  for the rest of the simulation. An instance of a covergroup embedded in
  a class, or of a covergroup of a package or the compilation unit, is
  sampled by a process with activation frames of its own, which runs in
  the runtime's loop, as `fork forever begin @(event); c.sample(); end
  join_none` written in a function does: while one lives, every time slot
  of the design runs in that loop instead of the compiled scheduler. For a
  type of a package or the compilation unit this holds for every instance,
  a module's declaration `p::cg c = new;` included. That
  process holds the instance for the rest of the simulation: an object
  whose class embeds a covergroup with a clocking event is never collected
  once its constructor ran. A covergroup with a clocking event
  that nothing constructs costs nothing. Covergroups are not available in the
  browser (WASI) build, which has no heap.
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

A design can call C functions declared with `import "DPI-C"`. `celox run`
links the shared libraries named by `--dpi-lib PATH` (repeatable) and by
`dpi_libs` in `celox.toml`. In the Rust API, DPI-C registration is a host
API of the builder:

```rust
extern "C" fn c_add(x: i32, y: i32) -> i32 { x.wrapping_add(y) }

// SAFETY: `c_add` and the functions of libmodel.so have the signatures
// their imports declare.
let mut sim = unsafe {
    Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
        .dpi_function("c_add", c_add as *const ())
        .dpi_library("libmodel.so")
}
.build()?;
```

Each import is linked by its C name at build time: `dpi_function`
registrations are searched first, then `dpi_library` libraries in order; an
unresolved name fails the build with a `Dpi` error. Both methods are
`unsafe`, because Celox cannot check that a C function matches its import.
`allow_unlinked_dpi_for_elaboration()` builds a design despite unresolved
imports, for an elaboration that never runs it (the sv-tests runner's
elaboration mode, which links no C code as other tools' does not): a call of
such an import is a run-time error that names the import and says it was
elaborated without its C body. It is off unless requested; simulation and
every other build keep the error.

On POSIX hosts, repeat `--dpi-source FILE` for each source file. For
example, `celox run top.sv --dpi-source model.c --dpi-source driver.cpp`
compiles the C code with `cc` and uses `c++` for the C++ code and final link.
C++ sources can use the extensions `.cc`, `.cpp`, `.cxx` and `.C`.
Celox provides `svdpi.h` for the standard types and APIs and `sv_dpi.h` for
design-specific callback prototypes. Use `extern "C"` for DPI entry points
defined in C++ when the generated header does not declare them.

For SV3.1a code, `import "DPI"` and `export "DPI"` select the deprecated
packed array interface (IEEE 1800-2023 H.14). Celox warns on each declaration.
Include `svdpi.h` for the opaque `svBitPackedArrRef` and `svLogicPackedArrRef`
handles and accessors, or `svdpi_src.h` to also declare packed storage with
`SV_BIT_PACKED_ARRAY` and `SV_LOGIC_PACKED_ARRAY`. Use one specifier for all
declarations of a C symbol. Switching to `"DPI-C"` may require changes
to the C code.

On Linux, libraries passed to `celox run --dpi-lib` can also call back into SV.
On Linux with glibc, each simulation loads its precompiled callback libraries
and their dependencies in a separate loader namespace. On other Linux systems,
run simulations that use the same callback library in separate processes.

The deprecated SV3.1a function `svPutPartSelectLogic` has two binary
signatures. By default, the second argument is a `const svLogicVec32 *`
as in Verilator's `svdpi.h`. When compiling C11 or C++ with Celox's header,
you can also pass a word by value. The header adapts that call for you.

If a precompiled Linux model passes a word by value as specified in
IEEE 1800-2023 H.14.2, use
`celox run top.sv --dpi-lib model.so --dpi-logic-part-select value`.
In Rust, pass `DpiLogicPartSelectAbi::Value` to
`DpiSources::prepare_with_logic_part_select_abi`. This choice also sets
the function signature for `--dpi-source`. All callers in the simulation
must agree on the ABI. A mismatch can crash the process. The second
argument of `svPutPartSelectBit` always passes by value.

| Aspect | Support |
| --- | --- |
| Declarations and call sites | Function imports in modules, interfaces, programs, generate blocks, packages and `$unit`. Calls from procedural statements, continuous assignments, `always_comb` and subroutines. Positional, named and default arguments |
| Interface calls | Call an import through an instance, interface port or virtual interface. A modport must list the subroutine as an `import` |
| Function types | `bit`, `logic`, integer types, `real`, `shortreal`, `chandle`, `string`, packed arrays, typedefs, enums, packed structs and unions, and fixed-layout unpacked structs. Results are small types or `void` under 35.5.5 |
| Array arguments | Fixed-size unpacked arrays and open arrays (35.5.6.1). Inputs can take array expressions, including selected rows and function results. Dynamic arrays and queues can hold wide packed vectors |
| Unqualified calls | A module or program can call an enclosing instance’s DPI import by name. Local declarations and subroutines of the caller’s compilation unit take precedence (23.8.1). A `context` import runs in the declaring instance |
| Interface writes | Exported module functions and tasks can write to interface members through a port without a modport. A selected modport still enforces its directions |
| Callbacks | A `context` import can call an exported function or task. Functions can call only functions. Tasks can wait for simulation time to advance in SV before returning to C |

For tasks and callbacks from Rust, pass preprocessed SV sources to
`DpiSources::prepare`. It inserts wrappers into those sources and compiles
the C code. Use the updated sources to build the simulation.

```rust
let model = celox::DpiSources::prepare(&mut sources, &[model_c], &[], &[])?;
let files = sources.iter().map(|(sv, path)| (sv.as_str(), path.as_path())).collect();
let builder = celox::Simulation::from_sv_sources(files, "Top");
// SAFETY: model_c is trusted and matches the prepared SV declarations.
let mut sim = unsafe { builder.dpi_sources(&model)? }.build()?;
```

Each builder gets its own callback scopes. Tasks, context imports and
exports declared at file scope use the compilation unit's types and
constants. Use `svGetScopeFromName` to look up a registered `$unit`,
package, module, program, interface or generate block. This includes
active generate blocks that declare ordinary SystemVerilog functions
without a DPI export.
If several files register compilation-unit scopes, look them up by
`$unit[i]`, where `i` is the zero-based source file index.
Use `svPutUserData` and `svGetUserData` to store data per scope.

A callback declared in a nested module can use constants and typedefs
from the enclosing module. Celox resolves them for each instance. For
example, when the parent defines `typedef bit [W-1:0] word_t;`, the
callback uses the parent's `W` even if the nested module declares its
own `W`. All active instances that share a C name must agree on the
callback layout.

A portless nested module with no explicit instance uses its declaration
name as its instance name. If `worker` is such a module inside `top.u`,
use `svGetScopeFromName("top.u.worker")` to find its scope.

An exported task can use `disable top.worker` to stop the named block
that called the import. If a named block disable, `disable fork` or
`p.kill()` ends the caller while C is waiting for an export, the suspended
imports resume from the innermost call outwards. Check
`svIsDisabledState()` when the export returns. A
disabled C task must return 1. A disabled C function must call
`svAckDisabledState()` before returning. Calling another export after
the disable or missing the acknowledgement ends the simulation with
an error (35.9).

The target of `disable` determines how control returns to C. If the
target is the imported task or one of its callers, the exported task
returns 1 and `svIsDisabledState()` returns 1. If the target is the
exported task itself, both return 0 and the C caller can make another
call. A disable applies to all active invocations of the target in
the selected instance, including recursive calls through C. It ends
the processes that those invocations started with `fork`, even after
`join_none`. Processes that the caller started before entering the
task keep running.

For the exact 64-bit tick count, set `t.type = sv_sim_time` and call
`svGetTime(NULL, &t)`. Combine `t.high` and `t.low` as unsigned words.
Passing a scope rounds the count to that scope's time unit. For a
fractional result in that unit, use `sv_scaled_real_time` and read `t.real`.

Callbacks support local and package typedefs, enums, packed structs and
unions, and fixed-size arrays. For unpacked structs, the generated C
header keeps an unescaped SV typedef name when it is unambiguous and
usable in both C and C++. Celox generates a name for anonymous types,
escaped names, keywords and names that clash with other declarations.
For example, an unpacked struct on the first argument of a callback with the C name
`total` gets the C type `celox_dpi_total_0_t`. The suffix uses the zero-based
position where the type was first declared. A member that cannot keep its
SV name becomes `celox_dpi_field_N`, where `N` is its zero-based position
in the struct. Celox appends underscores to avoid existing names.
The generated `sv_dpi.h` declares the C layout, including nested structs,
strings, packed vectors and fixed-size array members. For a member
declared as `item_t items[5:4]`, C accesses
`items[4]` as `items[0]` and `items[5]` as `items[1]`. Each element
includes the padding in `sizeof(item_t)`. Declarations sharing a C name
must agree on types, directions and array bounds.

Open arrays are permitted on imports. Dynamic arrays and queues can be
passed to `input` and `inout` open arrays, including arrays of fixed-size
rows such as `int data[][5:3]`. The dimensions can come from a typedef.
With `typedef int rows_t[][5:3];`, an imported formal `input rows_t data`
keeps the caller's outer bounds and uses `[5:3]` for each row.

An unsized packed dimension can use a scalar typedef. Given
`typedef logic sample_t;`, the import formal `inout sample_t [] a[]`
accepts `logic [40:0] data[3:2]`. In C, `svSize(a, 0)` returns 41 and
`svSize(a, 1)` returns 2. The typedef itself cannot include another
packed dimension.

Elements can be unpacked structs with
integral, string, `real` or `shortreal` fields. A fixed-size array field may
contain integers, enums, packed structs, packed unions (including tagged unions),
`real`, `shortreal`, `string` or `chandle` values. An array of records can mix
two-state and four-state integers, `real`, `shortreal`, `chandle` and `string`
in each element. For example, if each record contains `string words[5:4]`,
`items[5].words[4]` in SV maps to `items[1].words[0]` in C for the declaration
above. Celox preserves the strings across a timed callback and copies back
the updated fields when the call returns.

An import can update a fixed array inside a class's unpacked struct property.
For example, given a member `logic [8:0] flags[-1:0]`, passing `h.item.flags`
to `inout logic [8:0] flags[]` gives C the bounds −1 and 0. If a callback
changes another member of `h.item`, copying back the flags preserves that change.

Inner dimensions can also have variable length. When rows differ in length,
`svGetArrayPtr` returns null and `svSizeOfArray` returns zero. Access each
element by its indices, for example with `svGetArrElemPtr2`. An index
outside the selected row returns null.

Call exports after registration, for example from an `initial` block.
`svSetScope` selects the instance for the next callback. For example, a
context import in a module can call a task exported by an interface or a
function exported by one iteration of a generate loop. Look up the full
elaborated name, such as `top.bank[1].bus`, and restore the previous scope
after the call. The export uses the selected instance's variables.
In a `context` import, `svGetCallerInfo(&file, &line)` returns 1 and reports
the logical filename and line of the SV call, including any `` `line ``
directives. A nested call has its own location. If the location is
unavailable, the function returns 0 and leaves both outputs unchanged.

Run and drop a simulation on the same host thread while a C task is suspended.
While an import waits for an exported task, saving or restoring a checkpoint
or state file fails with `CheckpointError::ExternalSystemTasks`. After the
import returns, an in-memory checkpoint can capture SV state. It excludes
C globals. State files also cannot store live class handles, including
the objects that dispatch DPI callbacks.
With a prepared native DPI-C instance, `Differential` and `DifferentialRuns`
run only the primary simulation. The shadow cannot restore C globals or
suspended callbacks. See `scheduler_stats().unchecked` for the reason.

Functions with floating-point signatures or more than 16 arguments use the
host C compiler (`cl` on MSVC, otherwise `cc`) during simulator construction.
On Linux, precompiled libraries referencing the array API also need `cc`.

Fixed-size unpacked arrays use C layout, with the lowest index first along
each dimension. An array element can be an unpacked struct that combines
two-state and four-state fields, floating-point values, strings and `chandle` fields.
A dynamic array or queue can be passed to a fixed-size
formal with an equivalent element type. The length must match on entry
for `input` and `inout`. An `output` replaces the contents on return.
If a bounded queue is too small, it keeps the first elements and Celox
issues a warning.

Open arrays use `svOpenArrayHandle` for every direction.
For `svLeft`, `svRight`, `svSize` and related queries, dimension 0 selects
the packed part and dimension 1 selects the outermost unpacked dimension.
For example, passing `int a[3:1]` to `input int a[]` gives `svLeft(a, 1)`
equal to 3 and `svRight(a, 1)` equal to 1. The first element in memory is
at `svGetArrElemPtr1(a, 1)`.

Passing `bank[i]` from `int bank[2][5:3]` preserves the row's bounds
`[5:3]`. Passing a slice such as `bank[i][5:4]` gives a new range
`[0:1]`. For a writable selection, Celox evaluates the index once
and writes the result back to that selection when the call returns.

The same rules apply to fixed arrays of unpacked structs. For
`item_t data[4:2]`, passing `data[5 -: 3]` to an `inout` open array gives
C three records at indices 0, 1 and 2. The record at index 0 corresponds to the
out-of-bounds index 5 and has the default field values. Only indices
1 and 2 are copied back to `data[4]` and `data[3]`, respectively.

A fixed-size array property can also supply a slice. For example, given
`int data[2][6:3]` in a class, `obj.data[row][start -: 2]` passes two
elements to an open array. An imported task captures the object and both
indices before entering C. If a callback changes other elements while the
task is suspended, those changes survive the write back to the slice.

Dynamic arrays, queues and associative arrays can hold fixed-size rows.
For example, with `int rows[][3:0]`, passing `rows[i][2:1]` to
`inout int a[]` gives C a two-element array. Indices 0 and 1 correspond
to elements 2 and 1 of the selected row. With `int rows[string][3:0]`,
`rows[key][2:1]` works the same way. The import keeps the original index
or key across a callback.

A slice of a dynamic array has a fixed number of elements. For example,
`a[i +: 3]` passes three elements even if `i` is negative. An invalid
index supplies the element type's default value. Copy-out updates only
valid indices. A range such as `a[3:1]` passes elements 3, 2 and 1, in
that order. Both bounds of a range must be constant.

A queue slice can supply an `inout` argument. Use `q[first:last]`,
`q[base +: width]` or `q[base -: width]`. Indexed slices evaluate
the base once and require a positive constant width. Both directions
pass the selected elements to C in increasing index order.
In `rows[i++][$-1:$]`, Celox evaluates `i++` once. Both uses of `$`
refer to the last index of that same queue before the call.
The range is clipped to the queue. A reversed range or an unknown
bound gives C an empty array. On return Celox writes back to the
original range, preserving changes to other elements made during
a callback. A fixed-size `output` must have exactly as many elements
as the selected slice, even for a bounded queue.

A scalar `output` or `inout` argument is a pointer to its C type (a pointer
to `const char *` for `string`). A string or packed array passed to the
function is valid until it returns; a string it returns or writes to an
`output` is copied when it returns. In two-state simulation, unknown bits a
function writes to a `logic` argument read as zero. An `always @*` block
that calls an import runs when what it reads changes (9.4.2.2) and no more
often: a C function whose result changes without a change of its
SystemVerilog arguments is not called again until one changes.

Celox provides the UVM C library functions for matching import declarations
in any scope. A matching declaration takes precedence over a user C
implementation. Other context imports and exports, including those in
`uvm_pkg`, can use native code in the same simulation.
The `uvm_re_*` functions use the Rust
`regex` crate, whose syntax differs from POSIX extended regular expressions
in rare constructs; `uvm_dpi_get_next_arg_c` returns `celox` followed by
the plusargs and `uvm_dpi_get_tool_name_c` returns `Celox`. `uvm_hdl_read` reads an integral signal by hierarchical name, including packed
bit- and part-selects and individual elements of fixed-size unpacked arrays.
For example, `top.bank[6][0][7:4]` selects four bits of a memory word.
`uvm_hdl_check_path` checks whether the path exists. `uvm_hdl_signal_size`
returns the selected width in bits. For a whole array or a subarray,
it returns the number of elements in the first remaining dimension.
Both return zero for an unknown path. Other `uvm_hdl_*` and `uvm_polling_*` functions report
the facility as unavailable. UVM 1.2's `uvm_re_match`, `uvm_glob_to_re`,
`uvm_dump_re_cache`, `uvm_dpi_regcomp`, `uvm_dpi_regexec`, and
`uvm_dpi_regfree` are provided too. Their reports (`UVM/DPI/REGEX_INV`,
`UVM/DPI/REGEX_MAX`, `UVM/DPI/REGCOMP`, and the cache message) go through
the function the UVM package exports for them, `m__uvm_report_dpi`, as UVM's
C library makes them, so they count as UVM reports; the text after
`invalid glob or regular expression` is the `regex` crate's reason, not
`regerror`'s.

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
