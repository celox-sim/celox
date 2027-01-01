---
outline: [2, 3]
---

# DPI-C imports and callbacks

See [DPI-C requirements](./systemverilog-reference#dpi-c-imports) for host dependencies
and restrictions on saving and restoring state.

## Link C code {#linking}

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

## Legacy DPI and binary compatibility {#legacy}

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

## Types and call sites {#signatures}

| Aspect | Support |
| --- | --- |
| Declarations and call sites | Function imports in modules, interfaces, programs, generate blocks, packages and `$unit`. Calls from procedural statements, continuous assignments, `always_comb` and subroutines. Positional, named and default arguments |
| Interface calls | Call an import through an instance, interface port or virtual interface. A modport must list the subroutine as an `import` |
| Function types | `bit`, `logic`, integer types, `real`, `shortreal`, `chandle`, `string`, packed arrays, typedefs, enums, packed structs and unions, and fixed-layout unpacked structs. Results are small types or `void` under 35.5.5 |
| Array arguments | Fixed-size unpacked arrays and open arrays (35.5.6.1). Inputs can take array expressions, including selected rows and function results. Dynamic arrays and queues can hold wide packed vectors |
| Unqualified calls | A module or program can call an enclosing instance’s DPI import by name. Local declarations and subroutines of the caller’s compilation unit take precedence (23.8.1). A `context` import runs in the declaring instance |
| Interface writes | Exported module functions and tasks can write to interface members through a port without a modport. A selected modport still enforces its directions |
| Callbacks | A `context` import can call an exported function or task. Functions can call only functions. Tasks can wait for simulation time to advance in SV before returning to C |

## Callback scopes and tasks {#callbacks}

In Rust, `dpi_library` loads a library directly. For tasks, calls to
exported SV code or scope lookups such as `svGetScope`, pass preprocessed
SV sources to `DpiSources::prepare`. It adds wrappers to the SV sources and
compiles the native code. On Linux you can also pass precompiled libraries
as its fourth argument. Build the simulation from the updated SV sources
and attach the prepared model with `dpi_sources`.

For a SystemVerilog design, `celox run --top Top -GN=3` uses the instances
under `Top` with `N` set to 3 when generating the C header. Repeat `--top`
to select several modules. With `--top Run:config`, the header uses the
configuration's design roots and top parameter values. A command-line
override (`-G`) takes precedence and requires a single top. Instances
that use the same C function must agree on its signature.

In Rust, pass the same tops and parameter literals to
`DpiSources::prepare_with_options` and to the simulation builder.
An empty `tops` list keeps all roots, as in `DpiSources::prepare`.

```rust
let options = celox::DpiSourceOptions {
    tops: vec!["Top".into()],
    parameters: [("N".into(), "3".into())].into(),
    ..Default::default()
};
let model = celox::DpiSources::prepare_with_options(
    &mut sources, &[model_c], &[], &[], &options,
)?;
let files = sources.iter().map(|(sv, path)| (sv.as_str(), path.as_path())).collect();
let builder = celox::Simulation::from_sv_sources(files, "Top").param_literal("N", "3");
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

A program nested in an interface can call the interface's imports by
name. Another module or program can use a hierarchical name to select
the interface instance. For example, if `channel` is an array of
interfaces, a call to `$root.top.channel[1].query(17, result)` runs the
`context` task `query` in `top.channel[1]`. During that call,
`svGetScope()` returns the handle for that element. C can call its
exports without switching scopes.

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

## Callback arguments and open arrays {#arguments}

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

## Registration, threads and checkpoints {#lifetime}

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

## C calling conventions and array layout {#array-layout}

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

## Dynamic arrays, queues and slices {#containers}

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

## UVM functions {#uvm}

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
