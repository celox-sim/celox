---
outline: [2, 3]
---

# SystemVerilog Conformance and Deviations

For setup and a first simulation, start with [SystemVerilog Support](./systemverilog).

## Baseline: IEEE 1800-2023 {#what-is-supported}

This page covers Celox [limitations](#partial-support), [deviations](#intentional-deviations),
[implementation choices](#semantics-worth-knowing) and the [execution model](#celox-execution-model).
See the [verification results](/verification/) for measured conformance.

### Conformance scope: standard vs. non-standard code

An `Unsupported` diagnostic names the construct and its tracking issue or [#88](https://github.com/celox-sim/celox/issues/88).
[Strict mode](./celox-toml.md#diagnostics) (`strict = true`, `--strict` or `.strict(true)`) turns
[compatibility warnings](#deviations-nonstandard-code) and `inferred_latch` into errors by default.
Please [report a bug](https://github.com/celox-sim/celox/issues) for any unlisted difference on valid code
or any nonstandard code accepted in strict mode outside documented extensions.

## Finding unsupported forms {#what-is-not-supported}

See [Partially supported features](#partial-support) and [Narrow limitations](#narrow-limitations)
for forms permitted by IEEE 1800-2023 that Celox cannot handle.

## Partially supported features {#partial-support}

| Feature | Celox limitations |
| --- | --- |
| **Checker instantiation (17.3)** | Instantiations in procedural code |
| **`PATHPULSE$` (30.7.1)** | Limits longer than the path delay, paths without one fixed delay and one pair of limits per output, vector outputs, edge-sensitive paths and SDF annotation |
| **`pulsestyle_onevent` / `pulsestyle_ondetect` (30.7.4.1)** | On-detect filtering to X when the error limit is shorter than the path delay. Selected output bits or multiple style declarations for one output |
| **`showcancelled` / `noshowcancelled` (30.7.4.2)** | Declarations for selected output bits or repeated declarations for one output. The path restrictions above also apply when explicit pulse limits are used |
| **System timing checks (31)** | Negative limits, timestamp and timecheck conditions, and delayed terminals for `$setuphold` and `$recrem`. No `$timeskew`, `$fullskew` or `$nochange`. See [timing restrictions](#ports-and-gates) |
| **`disable` (9.6.2)** | Targets in another instance. See also [call and scope restrictions](#timing-controls) |
| **Parallel blocks (9.3.2)** | `fork` in `always_ff`. See [process scheduling](#timing-controls) for initialization and `final` |
| **`inside` expressions (11.4.13)** | Arrays of handles and fixed-array expressions with side effects |
| **`case … inside` (12.5.4)** | Arrays of handles and nested dynamic containers |
| **PLA tasks (20.16)** | Terms or memory words with multiple packed dimensions and memories over 65,536 bits. Asynchronous tasks also exclude calls outside `initial`, input expressions with side effects and local outputs |
| **Optional system tasks and functions (Annex D)** | `$countdrivers`, `$save` and `$restart`, among others |

Celox reports unimplemented calls by name even in unused code.

### Ports, nets, `defparam`, and gate primitives {#ports-and-gates}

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

Celox applies each `bind` directive once, even when the enclosing module has
several instances. The bound instance sees the target scope's `$unit` declarations.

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

When a declaration initializer calls a function containing `fork … join_none`,
Celox reports a run-time error only if the call reaches the fork (13.4.4).
A `fork … join_none` in a [`final` procedure](./systemverilog-execution#final-procedures) initializes
its child processes, but they never start.

| Construct | Not supported |
| --- | --- |
| **Named blocks and `disable` (9.3.4, 9.3.5, 9.6.2, 23.8)** | Forks with `join_none`, overlapping activations, process-sensitive operations, or multiple call sites for an enclosing task. Task targets outside module scope. For ordinary tasks without a DPI import or export, indirect, reentrant, detached, or process-sensitive calls. Labels on non-block statements and other hierarchical paths. Module-qualified targets in generate or subroutine scopes, under intervening named scopes, or with conflicting names |
| **General `@(...)` event expressions** | Impure function calls and named-event `iff` conditions reading class properties or static task arguments |
| **Class properties in `@(...)`** | Class properties inside a larger expression, through a function, or in a container held by a property; an `iff` on a property item reading anything written outside the waiting process; an expression item, or an `iff` other than a 1-bit variable, in the same event list as a property item |
| **`wait (condition)`** | Conditions that read a static task argument, `rand_mode()`, or `constraint_mode()`. Conditions that read class properties and call an effectful function, read the time, or use random numbers. Read-only calls to `mailbox.num()` and `process.status()` are supported |
| **Fork-shared automatic locals** | Compound event expressions with mixed global/static dependencies, foreign calls, functions retaining scratch state, or implicit writes to a watched operand from a function, seed/plusargs result, or system task such as `$readmemh` |

### Clocking blocks {#clocking-blocks}

| Feature | Celox limitations |
| --- | --- |
| **Declarations (14.3, 14.4)** | `$global_clock` (14.14), property, sequence and `let` declarations in a clocking block, named local clocking blocks in generate blocks |
| **Clockvars (14.5)** | Unpacked structures except direct variable inputs, containers (including those inside structures), and unpacked arrays of structures, real numbers, strings, events, class handles or unpacked unions |

### Named events and mailboxes {#named-events}

Celox does not support arrays of events (15.5), event ports, event members of unpacked
structures, functions returning an `event` and `triggered` in a `wait` that needs separate pattern setup.

#### Mailboxes {#mailboxes}

As an extension, Celox accepts some whole unpacked structures as `mailbox` messages.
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

| Feature | Celox limitations |
| --- | --- |
| **Scope `randomize()` / `std::randomize()` (18.12)** | `with` constraints on real variables or variables wider than 64 bits. Enums whose named values Celox cannot resolve to known bits. Unpacked array arguments |
| **Class properties (18.3–18.4)** | Unpacked structure properties, static `randc` properties, `randc` arrays and arrays of real numbers. Enums whose named values Celox cannot resolve to known bits. `randc` domains over 16 bits or 65,536 enum members |
| **Constraint expressions (18.5)** | On values wider than 64 bits, multiplication, division, remainder and variable shifts. Constrained values over 65,536 bits |
| **Array constraints (18.5.4, 18.5.7)** | `unique` on associative arrays or an array member of another object reached through a handle. A solver-chosen index into an array of more than 1,024 elements. Dynamic packed selects whose index expression is wider than 64 bits |
| **Other constraint expressions (18.5)** | Four-state static properties read as state and four-state members of other objects. Static properties of an object reached through a `rand` handle. `dist` with `default :/`, solver-dependent weights or `:=` range bounds. `$countbits` with nonconstant control bits. Class function calls in loops, inline constraints or other calls. Multi-statement constraint functions on child objects. Typed parameters in constraints. Associative arrays, caller arrays and nested arrays in `inside` sets |
| **Inline `randomize() with { .. }` (18.7)** | Aggregate caller-scope inputs; typed parameter inputs; `local::` naming a property of the caller's class; caller expressions computed from a random variable (`memory[h.addr]` with `rand addr`); unqualified receiver `static` properties (rejected rather than falling back to a caller variable of the same name) |
| **`randsequence` (18.17)** | Recursive productions; non-`input` formals; formals or values of unpacked, dynamically sized, or `event` types |

See [Random numbers](#random-numbers) for solver choices and `rand join` probabilities.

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
| **Options (19.7, 19.7.1)** | `type_option.strobe = 1` for clocked covergroups embedded in a class or declared in a package or compilation unit. Nonblocking assignments to members. Using `option` or `type_option` as a whole structure |
| **Sampling (19.3, 19.8.1)** | Clocked instances cannot be constructed from package or compilation-unit initializers. Class-embedded, package and compilation-unit clocked instances cannot be constructed from `always_comb`, `always_latch`, `always_ff`, continuous assignments or `final`, including through calls. Interface clocked instances cannot be constructed by functions called through interface ports. No embedded-group events or `iff` on value members reached through handle properties, events naming group arguments, block events, clocked sampling under [`Simulator`](./systemverilog-execution#covergroups), or `sample()` in sequence match items. |
| **Arguments (19.3, 19.8.1)** | Group `ref` arguments require a module, interface or program declaration initializer, including in generate blocks. The instance variable cannot be reassigned or sampled through an alias. A `ref` actual must be explicit and integral or a fixed integral array. Hierarchical names, nonstatic class properties, members other than those of unpacked struct variables, variable indices and dynamic-container elements are unsupported. No unpacked input arguments. Inputs read at sample time must be integral, `real`, `shortreal`, strings, or class handles. |
| **Construction (19.4)** | Constructing an embedded covergroup through another handle in the parent class constructor (`other.cg = new;`) |
| **Type names (20.6.1)** | `$typename` of a covergroup type, of a variable of one, or of an array or structure that holds one |
| **Results (19.9)** | Assertion coverage, including immediate `cover`, and clause 40 code coverage |

### I/O, formatting, and system tasks {#formatted-output-to-strings}

Runtime I/O (`$fopen`, file `$display`/`$write`, `$system`, plusargs, `$sformatf` family, etc.) requires a timed `Simulation` process — calls from combinational processes and continuous assignments are rejected. `$system` is unsupported on WebAssembly hosts. For `$readmemh` and `$readmemb`, see [Memory files](./systemverilog-execution#memory-files).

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
| **Time queries, `$timeformat`, and `%t`** | `%t` of a `string` value; `$timeunit`/`$timeprecision`/`$printtimescale` on selected instance array elements or generate paths. `$timeformat` accepts units −15 to 2, precision and field width 0 to 4,096, and suffixes of at most 32 bytes after packed-value padding is removed. See [Time and precision](#time-and-precision). |

## Narrow limitations in otherwise supported features {#narrow-limitations}

- **Set membership (11.4.13, 12.5.4)** expands at most 65,536 elements per fixed array in `inside` expressions and `case … inside` items.

- **Enumeration ranges (6.19.2)** generate up to 65,536 members per range. Counts must be positive, and both endpoints of a range must be known, nonnegative integral numbers. Suffixes can exceed 64 bits. An explicit value initializes the first generated member. Subsequent values increase by one, even when the suffixes decrease.
- **Design structure:**
  - Non-ANSI port expressions such as `module m({a, b}, c[3:0], .p(d))` ([#1953](https://github.com/celox-sim/celox/issues/1953)); plain non-ANSI ports (a header of port names with body declarations) are supported.
  - Implicit nets declared by port connections of an instance inside a generate block (6.10): an input connection reading one is rejected, and one driven only by outputs becomes a net of the module rather than of the block.
  - Module instance arrays are limited to one dimension.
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

- **Program continuous assignments (4.5).** Celox evaluates them with the
  design's combinational logic. Design logic written by a program settles
  during the Reactive region set, so the program sees new values after `#0`.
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
- **`$exit` outside a program (24.7).** Celox issues the compile-time warning
  [`exit_outside_program`](./celox-toml.md#diagnostics) even in unused functions.
- **UVM DPI functions are built in.** Celox recognizes imports by their
  C name and UVM prototype. See [DPI-C imports](#dpi-c-imports).
- **Opt-in [compatibility modes](./celox-toml.md#compatibility).**
  `legacy_empty_reductions` and `shared_always_temporary` are off by default.

### Permissive acceptance of non-standard code {#deviations-nonstandard-code}

These extensions warn by default and become errors in strict mode.
Per-code settings in [`[diagnostics]`](./celox-toml.md#diagnostics) take precedence.

| Diagnostic | What Celox accepts or does |
| --- | --- |
| `const_ref_port` | Module and program `const ref` ports are read-only. Celox warns once per declaration. This diagnostic does not apply to subroutine arguments. |
| `implicit_static_initializer` | Omitted `static` on an initialized static local (6.21). Run-time initializers require a procedure that runs once. |
| `include_trailing_semicolon` | Ignore semicolons after the filename in `` `include `` (22.4). |
| `mixed_timescale` | Use 1 ns / 1 ps for elements without a time scale in a design with mixed declarations (3.14.2.3). |
| `duplicate_module` | Keep the first module declaration in source order. |
| `interface_array_query` | `$size` on fixed-size interface arrays and their subarrays. |
| `interface_array_parameter` | Parameter shorthand such as `bus.WIDTH` on an interface array. |
| `unpacked_port_default` | Constant unpacked array defaults on `input` ports (23.2.2.4). |
| `multiple_always_ff_drivers` | Memory shared between `always_ff` and another edge-triggered process. |
| `packed_to_unpacked_assignment` | For fixed-size unpacked arrays, copy a packed value of equal width bit for bit, or fill each element with an unbased unsized literal. Also applies to port connections (7.6, 10.8). |
| `nonstandard_force_target` | Procedural `force` and `release` on constant bit or part selects and members of variables, or constant-index elements and their selects in fixed-size unpacked arrays of packed integrals (10.6.2). Array elements may also trigger `forced_array` for control size. |
| `psprintf_alias` | Treat `$psprintf` as `$sformatf`. |
| `initial_random_seed_query` | `$get_initial_random_seed` returns the initialization RNG seed without advancing the stream. |
| `isunbounded_literal` | `$isunbounded` returns 0 for integer literals. |
| `standalone_generate_block` | Treat a standalone block in `generate` as `if (1)`, preserving its scope. |
| `vector_strength_format` | For vector arguments to `%v` or `%V` in literal formats, print bit strengths from MSB to LSB separated by `_`. |

## Implementation-defined and unspecified behavior {#semantics-worth-knowing}

Where IEEE 1800-2023 leaves a choice to the implementation, or declares an
order unspecified or nondeterministic, Celox chooses as follows.
Portable code must not depend on these choices.

### Constant widths {#constant-widths}

Celox accepts up to 1,048,576 bits for parameters, constant concatenations
and part-selects. Replications, constants built bit by bit and values in
constant functions have a 65,536-bit limit (6.9.1, 7.4.1).

### Event scheduling {#timing-semantics}

- Celox normally evaluates continuous assignments, combinational logic
  and compound event expressions when a timed process suspends or ends.
  A pulse `a = 1; a = 0;` wakes `@(a)` but can go unseen by `@(a ^ b)`.
  A `#0` between writes makes both visible. Compound waits on fork-shared
  automatic locals observe each supported blocking write and call copy-out.
- Waiters see intermediate writes within `always_comb`, `always @*` and
  edge-triggered procedures. Across a child's output port the parent sees
  only the settled value.
- For `expr iff condition` with two variables, Celox tests the condition
  at each write of `expr`. For nets, compound expressions and writes by
  flip-flop domains ([#1830](https://github.com/celox-sim/celox/issues/1830)),
  it tests after combinational logic settles.
- A `wait` on a class property can be re-evaluated on a same-value write,
  a write to that property on another object or a `randomize()` call.
- With asynchronous reset, a clock that returns to its starting level
  within a time slot does not advance `$past` history (16.5).
- The order of `final` procedures is repeatable. Celox makes no ordering
  guarantee for package and module initializers that call functions or
  constructors.

### Time and precision {#time-and-precision}

The default time unit and precision are 1 ns / 1 ps (3.14.2.3).
`Simulation` counts global precision steps. Without a declared time scale
or a `$timeformat` override, `%t` displays picoseconds.

Celox rounds `%t` ties away from zero. A packed `$timeformat` suffix
ignores leading zero bytes, while a string literal retains embedded NULs.
Invalid constant arguments fail analysis. Values outside the
[accepted ranges](#formatted-output-to-strings) at run time stop simulation.

### Random numbers {#random-numbers}

- `$urandom` uses a deterministic 32-bit linear congruential generator.
  The state strings returned by `get_randstate` are specific to Celox.
  An invalid `set_randstate` string stops simulation (18.13.4, 18.13.5).
- Re-evaluating combinational logic with unchanged inputs consumes no
  additional random numbers.
- [Aplite](./aplite) samples ordinary constraint solutions uniformly,
  assuming independent uniform random words. Testing a `soft` constraint
  preserves the seed. Resource exhaustion is a runtime error.
- Celox diagnoses `solve before` cycles at run time after removing
  variables fixed by constraints. When the result of a four-state
  constraint depends on the chosen solution, Celox checks that solution
  for an indeterminate truth value.
- For `rand join` (18.17.5), Celox evaluates the bias once. At each step
  it chooses a production with the fewest remaining items (bias below 0.5)
  or the most (above 0.5) with probability |2 × bias − 1|. Otherwise it
  chooses uniformly among all unfinished productions.

### Host-dependent results

- `$ferror` codes and messages depend on the host. FD 0 also reports the
  last `$fopen` failure.
- `$system` uses the host's exit-status encoding. Relative paths resolve
  from the host process's working directory.
- `$fgets` leaves its destination unchanged when it reads no bytes (21.3.4.2).

## Celox execution model {#celox-execution-model}

Use [`Simulation` for timed processes](./systemverilog-execution#processes).
`Simulator` can drive clocked logic and combinational logic. Building it for
a design that requires a process returns `ProcessRequiresSimulation`.

- [Host clocks and resets](./systemverilog-execution#clocks), [top-level modules](./systemverilog-execution#tops) and [signal names](./systemverilog-execution#names)
- <a id="final-procedures"></a> [Termination and `final`](./systemverilog-execution#final-procedures). Reaching the end of `run_until()` does not run `final` procedures.
- [Reports](./systemverilog-execution#reports) and [loop errors](./systemverilog-execution#loop-progress)
- [Covergroup scheduling](./systemverilog-execution#covergroups) and [what checkpoints preserve](./systemverilog-execution#checkpoints)
- <a id="memory-files"></a> [Memory files](./systemverilog-execution#memory-files). `$readmemh` and `$readmemb` look up relative paths in the working directory of the running simulation.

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
