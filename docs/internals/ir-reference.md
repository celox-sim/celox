# SIR Intermediate Representation Reference

SIR (Simulator Intermediate Representation) is Celox's source- and target-independent execution
IR. The frontend consumes source-language-owned symbolic structures before producing SIR; native
x86-64, AArch64, Cranelift, and Wasm backends all consume the same laid-out
representation.

## Overview

-   **Register-based**: SSA-like representation using virtual registers (`RegisterId`)
-   **CFG representation**: Control flow via `BasicBlock` + `SIRTerminator`
-   **Region-qualified memory**: Bit-precision access through `RegionedAbsoluteAddr` and `SIROffset`

## Address System

| Type | Purpose | Stage |
| :--- | :--- | :--- |
| `VarId` | Frontend-local variable ID used by the current symbolic module representation | Frontend `SimModule` only |
| `AbsoluteAddrBase<VarId>` | Flattened frontend address before source identities are discarded | Frontend scheduling only |
| `SourceVarId` | Frontend-neutral variable ID projected from a parser/analyzer ID | Source lookup only |
| `SourceAddr` | An elaborated instance plus `SourceVarId` | Source lookup ↔ runtime-state projection |
| `StateAddr` (`AbsoluteAddr` facade alias) | Dense source-independent state-object ID | Design, SIR, optimization, runtime schema |
| `RegionedStateAddr` (`RegionedAbsoluteAddr` alias) | `StateAddr` qualified by Stable/Working/SparseWorking storage role | SIR and layout |
| `SignalRef` | Cached physical layout handle | Runtime access |

## Key Data Structures

### Phase artifacts

Frontend and compiler state are represented by distinct types. `SymbolicRtl` may contain SLT
arenas and source adapter references; `schedule_symbolic_rtl` consumes it and returns
`ScheduledRtl`, after which no `NodeId` or SLT arena is legal. The facade then uses the following
source-independent artifacts. There is no general object whose valid fields depend on which
passes happened to run.

`FrontendLookup` crosses the scheduling boundary temporarily. The compiler uses it for source
testbench lowering, then consumes it together with `ElaboratedDesign` to construct one normalized
`RuntimeDesign`. Analyzer-native IDs such as Veryl's `VarId` and `StrId` remain in frontend
compiler inputs and are discarded before `RuntimeProgram` is returned.

```rust
pub struct UnoptimizedSir {
    pub sir: SirProgram,
    pub layout_requirements: LayoutRequirements<AbsoluteAddr>,
    pub runtime: RuntimeProgram,
}

pub struct OptimizedSir {
    pub sir: SirProgram,
    pub layout_requirements: LayoutRequirements<AbsoluteAddr>,
    runtime: RuntimeProgram,
}

pub struct LaidOutProgram {
    pub sir: SirProgram,
    runtime: RuntimeProgram,
    layout: MemoryLayout,
}

pub struct RuntimeProgram {
    pub design: RuntimeDesign,
    pub runtime_schema: RuntimeSchema<AbsoluteAddr>,
    pub testbench: Option<TestbenchProgram<AbsoluteAddr>>,
}

pub struct SirProgram<EventAddr, StateAddr> {
    pub updates: StateUpdates<EventAddr, StateAddr>,
    pub parallel: Option<ParallelSirProgram<EventAddr, StateAddr>>,
    pub processes: Vec<ExecutionUnit<StateAddr>>,
    pub functions: Vec<FunctionUnit<StateAddr>>,
}

pub struct StateUpdates<E, A> {
    pub observe: Vec<ExecutionUnit<A>>,
    pub retained: Option<Vec<A>>,
    pub events: HashMap<E, EventUpdate<A>>,
}
```

-   **`UnoptimizedSir`**: Internal compiler-driver result before the backend-independent SIR pass pipeline.
-   **`OptimizedSir`**: The only pre-layout artifact accepted by layout construction.
-   **`LaidOutProgram`**: Immutable SIR plus finalized physical layout accepted by concrete backends. Layout requirements have been consumed.
-   **`RuntimeProgram`**: Normalized runtime design, runtime schema, and compiled testbench retained after code generation. `RuntimeDesign` is the sole owner of semantic state metadata, hierarchy, and path/source lookup indices; frontend module tables have already been discarded. It cannot contain SIR or layout requirements.
-   `updates.observe` refreshes observable outputs. `retained` identifies storage whose value can carry over to the next observation.
-   Each event selects its own transition. `Transition` runs with observations current. An optional `FromInputs` entry computes the inputs the transition needs directly. When it is absent, the executor can refresh observations and enter `Transition`.
-   When several edges must see the same old state, or when a domain's
    evaluation may halt (`RuntimeSchema::halt_domains`: `$finish`, `$stop`,
    `$fatal`, or a runtime error), the scheduler keeps and enters `Sample`
    before `Publish` so NBAs remain unpublished on halt. Scalar updates can use
    staged slots, and indexed memory writes can use sparse staging.
-   **`EventTopology::sensed_signals`**: Maps virtual multi-edge event handles
    (for example `clk@negedge -> clk`) directly to the physical signal whose
    storage they sense. Layout aliases these handles onto their physical signal
    with zero extra bytes and no combinational copy assignments, while keeping
    them hidden from user state reflection/VCD/`StateFile` state snapshots and
    preserving their canonical `<signal>@<suffix>` names for portable schedule
    serialization across native and direct backends.
-   **`layout_requirements`**: Semantic physical-layout constraints, including validated candidates mapping non-canonical → canonical state homes and `sensed_signals` event aliases. `IdentityStoreBypass` populates canonical state aliases; layout verifies representation compatibility before sharing memory and consumes the requirements when producing `LaidOutProgram`.

Cranelift oversized-function plans and x86 MIR/register allocation are backend-private results;
they are not fields of SIR artifacts.

### `ExecutionUnit`

The smallest unit of execution.

```rust
pub struct ExecutionUnit<A> {
    pub entry_block_id: BlockId,
    pub blocks: HashMap<BlockId, BasicBlock<A>>,
    pub register_map: HashMap<RegisterId, RegisterType>,
}
```

## Instruction Set

### Data Movement
-   `Imm(rd, value)`: Immediate value assignment

### Memory Access
-   `Load(rd, addr, offset, bits)`: Memory load with bit-precision offset
-   `Store(addr, offset, bits, rs, triggers)`: Memory store (RMW) with trigger notifications
-   `Commit(src, dst, offset, bits, triggers)`: Cross-region copy with trigger notifications

### Arithmetic and Logic
-   `Binary(rd, rs1, op, rs2)`: Binary operation (Add, Sub, Mul, And, Or, Xor, Shift, comparison, etc.)
-   `Unary(rd, op, rs)`: Unary operation (Not, Neg, etc.)

### Bit Manipulation
-   `Concat(rd, [msb..lsb])`: Register concatenation (first element is MSB). Pure data movement that preserves Z bits in 4-state mode.
-   `Slice(rd, rs, offset, width)`: Bit range extraction (`rd = rs[offset +: width]`)

### Select
-   `Mux(rd, cond, then_val, else_val)`: Conditional select. In 4-state mode, preserves exact mask bits (including Z) of the selected branch. When `cond` has X/Z bits, the result is all-X.

## Control Flow

-   `Jump(block_id, args)`: Unconditional branch (with block arguments)
-   `Branch { cond, true_block, false_block }`: Conditional branch
-   `Return`: End of execution
-   `Error(code)`: Runtime error

## MIR (Machine-level IR)

MIR sits between SIR and x86-64 machine code in the native backend pipeline. It is a word-level SSA IR where all operands are virtual registers (`VReg`).

### Key Differences from SIR

-   **Word-level**: Instructions operate on 64-bit values, not arbitrary bit widths
-   **3-operand form**: `(dst, src1, src2)` — the emit phase handles x86-64's 2-operand constraint
-   **Immediate forms**: Separate instruction variants for immediate operands (`AndImm`, `ShrImm`, `AddImm`, etc.)
-   **Hardware-specific**: Includes `UDiv`, `URem` (uses RAX/RDX), `Popcnt`, `Pext` (BMI2)

### MIR Instruction Categories

| Category | Instructions |
| :--- | :--- |
| Data movement | `Mov`, `LoadImm` |
| Memory access | `Load`, `Store`, indexed and bounded-indexed forms, direct RMW forms, `MemCopy`, sparse commits |
| ALU (register) | `Add`, `Sub`, `Mul`, `UMulHi`, `And`, `Or`, `Xor`, `Shr`, `Shl`, `Sar` |
| ALU (immediate) | `AndImm`, `OrImm`, `ShrImm`, `ShlImm`, `SarImm`, `AddImm`, `SubImm` |
| Comparison | `Cmp { kind }`, `CmpImm { kind }` |
| Division | `UDiv`, `URem` |
| Unary | `BitNot`, `Neg`, `Popcnt`, `Pext` |
| Select | `Select { cond, true_val, false_val }` (cmov) |
| Control flow | `Branch`, `Jump`, `Return`, `ReturnError` |

### Spill Descriptors

The register allocator uses `SpillDesc` to make cost-aware spill decisions:

```rust
pub enum SpillKind {
    /// Value lives in simulation state at a known location.
    /// Reload = load from [sim_base + byte_offset] (+ optional shift/mask).
    SimState { addr: RegionedAbsoluteAddr, bit_offset: usize, width_bits: usize },
    /// Backend-created alias of an exact simulation-state reload home.
    SimStateAlias { addr: RegionedAbsoluteAddr, bit_offset: usize, width_bits: usize },
    /// Intermediate value with no home in simulation state. Spill to a stack slot.
    Stack,
    /// Constant that can be cheaply rematerialized (mov imm).
    Remat { value: u64 },
}

pub struct SpillDesc {
    pub kind: SpillKind,
    /// Estimated cost (in x86-64 instructions) to reload this value.
    pub reload_cost: u8,
    /// Estimated cost to spill. 0 if the value is already in memory.
    pub spill_cost: u8,
    /// Per-definition provenance for reconstructing a value from a state write.
    state_insert: Option<StateInsertDesc>,
    /// Deferred exact 8/16/32/64-bit packed-state home selected by allocation.
    deferred_state_home: Option<PackedStateHome>,
}
```

`VReg` itself has no HDL bit width. MIR operations carry the target-relevant 32/64-bit machine
semantics, while `StateInsertDesc` and `PackedStateHome` describe proven relations to physical
state fragments. After reconstruction, sparse MemorySSA verification checks that every selected
state reload observes the exact materialized state-home version on every CFG path.
