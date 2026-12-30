/**
 * @celox-sim/celox — Core type definitions
 *
 * These types define the contract between:
 *   - Stream A (type generator): produces ModuleDefinition
 *   - Stream B (NAPI bindings): produces CreateResult / NativeHandles
 *   - Stream C (this package): consumes both
 */

// ---------------------------------------------------------------------------
// Module definition (produced by Stream A's `celox-gen-ts`)
// ---------------------------------------------------------------------------

/** A source file with its path and content. */
export interface SourceFile {
	readonly path: string;
	readonly content: string;
}

/**
 * A compiled module descriptor emitted by `celox-gen-ts`.
 * The type parameter `Ports` carries the generated port interface
 * (e.g. `AdderPorts`) so that `Simulator.create(Adder)` returns
 * a correctly-typed DUT accessor.
 */
export interface ModuleDefinition<Ports = Record<string, unknown>> {
	readonly __celox_module: true;
	readonly name: string;
	readonly sources: ReadonlyArray<SourceFile>;
	readonly ports: Record<string, PortInfo>;
	readonly events: string[];
	/** Absolute path to the Veryl project directory (set by Vite plugin). */
	readonly projectPath?: string;
	/** Default options baked in by the Vite plugin (e.g. via `?dse=` query). */
	readonly defaultOptions?: SimulatorOptions;
	/** Phantom field — never set at runtime. Carries the `Ports` type. */
	readonly __ports?: Ports;
}

/** Metadata for a single port / interface member. */
export interface PortInfo {
	readonly direction: "input" | "output" | "inout" | "internal";
	readonly type: "clock" | "reset" | "logic" | "bit" | "string";
	readonly width: number;
	readonly arrayDims?: readonly number[];
	readonly is4state?: boolean;
	/** Nested interface members (recursive). */
	readonly interface?: Record<string, PortInfo>;
}

// ---------------------------------------------------------------------------
// Signal layout (produced by Stream B's NAPI `create()`)
// ---------------------------------------------------------------------------

/**
 * Byte-level location of a signal inside the SharedArrayBuffer.
 * @internal
 */
export interface SignalLayout {
	/** Byte offset within the STABLE region. */
	readonly offset: number;
	/** Bit width of the signal. */
	readonly width: number;
	/** Number of bytes occupied (ceil(width/8)). */
	readonly byteSize: number;
	/** If true, a mask plane follows the value plane. */
	readonly is4state: boolean;
	readonly direction: "input" | "output" | "inout" | "internal";
	/** Byte stride between unpacked-array elements in native memory. */
	readonly arrayElementStride?: number;
	/** Byte size of one unpacked-array value or mask plane. */
	readonly arrayPlaneSize?: number;
	/** The Veryl type kind (e.g. "clock", "reset_async_high", "logic"). */
	readonly typeKind?: string;
	/** For reset signals, the name of the associated clock (from FfDeclaration). */
	readonly associatedClock?: string;
}

// ---------------------------------------------------------------------------
// NAPI handles (produced by Stream B)
// ---------------------------------------------------------------------------

/**
 * Metadata shared by frontend-owned native and WASM simulator handles.
 */
/**
 * Saved design state created by a handle's `checkpoint()`. Only a handle of
 * the same kind, built from the same design, can restore it.
 * @internal
 */
export interface NativeCheckpoint {
	/** Size of the saved design state in bytes. */
	readonly stateSize: number;
}

/**
 * Saved state of a time-based simulation handle.
 * @internal
 */
export interface NativeSimulationCheckpoint extends NativeCheckpoint {
	/** Simulation time at which the checkpoint was taken. */
	readonly time: number;
}

export interface StringHeapAccess {
	decodeString?(handle: number): string;
	encodeString?(text: string): number;
}

/** Bind native methods to their owning addon instance. */
export function bindStringHeap(raw: StringHeapAccess): StringHeapAccess {
	return {
		decodeString: raw.decodeString?.bind(raw),
		encodeString: raw.encodeString?.bind(raw),
	};
}

interface FrontendSimulatorHandleMetadata extends StringHeapAccess {
	readonly layoutJson: string;
	readonly eventsJson: string;
	readonly hierarchyJson: string;
	readonly warningsJson: string;
	readonly stableSize: number;
	readonly totalSize: number;
	dispose(): void;
}

/** Raw simulator handle returned by a frontend-owned native addon. */
export interface NativeFrontendSimulatorHandle
	extends FrontendSimulatorHandleMetadata {
	tick(eventId: number): void;
	tickN(eventId: number, count: number): void;
	/**
	 * Move event signals through coincident edges and run every domain
	 * sensitive to them: `rising[i]` gives the direction of `eventIds[i]`.
	 * `dirty` says whether combinational logic has pending changes (default
	 * `true`: it settles first). Returns whether combinational logic is
	 * settled afterwards. Absent on addons without explicit edges.
	 */
	edges?(eventIds: number[], rising: boolean[], dirty?: boolean): boolean;
	/** Whether the event's active edge is rising. */
	activeEdgeIsRising?(eventId: number): boolean;
	evalComb(): void;
	dump(timestamp: number): void;
	sharedMemory(): Uint8Array;
	/** Save the design state. Absent on addons without checkpoint support. */
	checkpoint?(): NativeCheckpoint;
	/** Restore a checkpoint and settle combinational logic. */
	restore?(checkpoint: NativeCheckpoint): void;
	/** Save every state object by path as state file bytes. */
	saveState?(): Uint8Array;
	/** Load state file bytes and settle combinational logic. */
	loadState?(bytes: Uint8Array): void;
	/** Continue the waveform in a new VCD file. */
	switchVcd?(path: string): void;
	/** The covergroup coverage report as JSON (`celox::CoverageReport`). */
	coverageJson?(): string;
	/** The coverage database as JSON (`celox::CoverageDatabase`). */
	coverageDbJson?(): string;
	/** Save the coverage database to `path` as pretty-printed JSON. */
	saveCoverageDb?(path: string): void;
	/** Load a coverage database from `path` and merge its type-level coverage. */
	loadCoverageDb?(path: string): void;
	/** Load a coverage database from JSON and merge its type-level coverage. */
	loadCoverageDbJson?(json: string): void;
	initialMemoryBytes?: never;
	combWasmBytes?: never;
	eventWasmBytes?: never;
}

/** Raw simulator handle returned by a frontend-owned WASM addon. */
export interface WasmFrontendSimulatorHandle
	extends FrontendSimulatorHandleMetadata {
	initialMemoryBytes(): Uint8Array | number[];
	combWasmBytes(): Uint8Array | number[];
	/** Internal floating-point helper for generated simulation modules. */
	evaluateFloat?(lhs: bigint, rhs: bigint, code: bigint): bigint;
	/** Internal heap helper for generated simulation modules, which loads
	 * the memory files of `$readmemh`. */
	heapCall?(code: bigint, a: bigint, b: bigint, c: bigint): bigint;
	eventWasmBytes(name: string): Uint8Array | number[];
	/**
	 * Per event name, the derived domains its ticks and edges run, as JSON.
	 * Absent on addons that predate explicit edges.
	 */
	edgePlansJson?(): string;
	/** The `"evalOnly"` or `"apply"` phase module of an event's kernels. */
	eventPhaseWasmBytes?(
		name: string,
		phase: "evalOnly" | "apply",
	): Uint8Array | number[];
	/**
	 * Offset where the checkpointable design state starts (it ends at
	 * `stableSize`). Absent on addons without checkpoint support.
	 */
	readonly stateOffset?: number;
	/** Identity of the checkpointable state layout. */
	readonly stateFingerprint?: string;
	tick?: never;
	tickN?: never;
	evalComb?: never;
	dump?: never;
	sharedMemory?: never;
}

/**
 * Raw simulator handle returned by a frontend-owned native or WASM addon.
 * Frontend packages pass this to `Simulator.fromFrontendHandle`.
 */
export type FrontendSimulatorHandle =
	NativeFrontendSimulatorHandle | WasmFrontendSimulatorHandle;

/**
 * Opaque handle returned by NAPI for event-based simulation.
 * @internal
 */
export interface NativeSimulatorHandle extends StringHeapAccess {
	tick(eventId: number): void;
	tickN(eventId: number, count: number): void;
	/**
	 * Move event signals through coincident edges and run every domain
	 * sensitive to them: `rising[i]` gives the direction of `eventIds[i]`.
	 * `dirty` says whether combinational logic has pending changes (default
	 * `true`: it settles first). Returns whether combinational logic is
	 * settled afterwards. Absent on addons without explicit edges.
	 */
	edges?(eventIds: number[], rising: boolean[], dirty?: boolean): boolean;
	/** Whether the event's active edge is rising. */
	activeEdgeIsRising?(eventId: number): boolean;
	evalComb(): void;
	dump(timestamp: number): void;
	dispose(): void;
	/**
	 * Whether the tiered backend has adopted its compiled tier.
	 * Present only on handles created through `newTiered()`; reads live so
	 * repeated calls track promotion progress.
	 */
	tierCompiled?(): boolean | null;
	/** Save the design state. Absent when the handle cannot checkpoint. */
	checkpoint?(): NativeCheckpoint;
	/** Restore a checkpoint and settle combinational logic. */
	restore?(checkpoint: NativeCheckpoint): void;
	/** Save every state object by path as state file bytes. */
	saveState?(): Uint8Array;
	/** Load state file bytes and settle combinational logic. */
	loadState?(bytes: Uint8Array): void;
	/** Continue the waveform in a new VCD file. */
	switchVcd?(path: string): void;
	/** The covergroup coverage of the simulator. */
	coverage?(): CoverageReport;
	/** Export the portable, mergeable coverage database. */
	coverageDatabase?(): CoverageDatabase;
	/** Save the coverage database to `path`. */
	saveCoverageDb?(path: string): void;
	/** Load and merge a coverage database from `path`. */
	loadCoverageDb?(path: string): void;
	/** Load and merge an in-memory coverage database. */
	loadCoverageDatabase?(db: CoverageDatabase): void;
}

/**
 * Opaque handle returned by NAPI for time-based simulation.
 * @internal
 */
/** The severity of a report (IEEE 1800-2023 20.10). */
export type Severity = "info" | "warning" | "error" | "fatal";

/** The assertion whose action block issued a report. */
export interface AssertionSite {
	/** The statement label, which names the assertion within its scope. */
	label?: string;
	directive: "assert" | "assume" | "cover";
	/** `"observed"` is `#0`. */
	deferral: "none" | "observed" | "final";
	/** Which action block issued the report. */
	outcome: "pass" | "fail";
}

/**
 * What a severity task (`$info`, `$warning`, `$error`, `$fatal`) reports.
 * `message` holds the formatted bytes; decode them explicitly when the
 * design emits text.
 */
export interface Report {
	kind: "report";
	severity: Severity;
	message: Uint8Array;
	/** The simulation time, when it is known (see `Simulation.setFailOn`). */
	time?: number;
	/** The hierarchical name of the scope that issued the report. */
	scope?: string;
	/** The file and line of the task call. */
	file?: string;
	line?: number;
	assertion?: AssertionSite;
}

/** A runtime event a simulation drains with `drainRuntimeEvents()`. */
export type RuntimeEvent =
	| { kind: "display" | "write"; message: Uint8Array }
	| Report
	| { kind: "finish" | "stop" }
	/** Events the design's event buffer overwrote before they were drained. */
	| { kind: "missed"; count: number };

/**
 * The covergroup coverage of a simulation (IEEE 1800-2023 clause 19), as
 * `Simulation.coverage()` returns it: an object parsed from the JSON of the
 * Rust `celox::CoverageReport`. Every field is always present.
 *
 * Coverage values are percentages. Hit counts, sample counts and bin
 * counts are 64-bit unsigned integers in the simulator and JavaScript
 * numbers here: exact up to `Number.MAX_SAFE_INTEGER` (2^53 - 1), rounded
 * above it.
 */
export interface CoverageReport {
	/** What `$get_coverage()` gives now: 100 without an instance. */
	coverage: number;
	/** The covergroup types that have an instance, by name. */
	covergroups: CovergroupReport[];
}

/** A covergroup type, with the bins of all its instances. */
export interface CovergroupReport {
	/** The hierarchical name of the type, such as `"Top.cg"`. */
	name: string;
	/** `type_option.comment`; `weight` and `goal` are `type_option` too. */
	comment: string;
	weight: number;
	goal: number;
	mergeInstances: boolean;
	/** What `get_coverage()` gives, in percent. */
	coverage: number;
	/** The covered bins and the bins, as `get_coverage(covered, total)`. */
	covered: number;
	total: number;
	/**
	 * The coverpoints and crosses with the bins of all instances, where the
	 * bins of one name are one bin whose hits add up (19.11.3).
	 */
	items: CoverItemReport[];
	/** The instances in the order they were created. */
	instances: CovergroupInstanceReport[];
}

/** An instance of a covergroup. */
export interface CovergroupInstanceReport {
	/** `option.name`, such as `"Top.cg#0"` when the design sets none. */
	name: string;
	comment: string;
	weight: number;
	goal: number;
	atLeast: number;
	perInstance: boolean;
	/** Whether `stop()` was not the last of its `start()` and `stop()`. */
	collecting: boolean;
	/** Whether the object of the instance is still reachable. */
	live: boolean;
	/** The samples taken while the instance was collecting. */
	samples: number;
	/** What `get_inst_coverage()` gives, in percent. */
	coverage: number;
	covered: number;
	total: number;
	/** The coverpoints in declaration order, then the crosses. */
	items: CoverItemReport[];
}

/** A coverpoint or a cross. */
export interface CoverItemReport {
	name: string;
	kind: "coverpoint" | "cross";
	/** The coverpoints a cross crosses; empty for a coverpoint. */
	coverpoints: string[];
	comment: string;
	weight: number;
	goal: number;
	atLeast: number;
	coverage: number;
	covered: number;
	total: number;
	/**
	 * The bins that have a value. A `default` bin array (`bins d[] = default;`)
	 * has a bin of kind `"default"` for each value that was sampled, named
	 * by the value, such as `"d[11]"`. Of a cross, its declared bins, then
	 * the automatic bins that were sampled and as many unsampled ones as
	 * `option.cross_num_print_missing` asks for.
	 */
	bins: BinReport[];
	/**
	 * For a cross, the number of unlisted automatic bins. For a coverpoint,
	 * the hits an older checkpoint stored without their default-bin values.
	 */
	omittedBins: number;
}

/** A bin with its hits. */
export interface BinReport {
	/** The name as 19.11.3 gives it, such as `"lo"`, `"auto[3]"` or `"<lo,auto[1]>"`. */
	name: string;
	/**
	 * `"bins"` counts towards coverage; `"default"` is a `default` or
	 * `default sequence` bin, `"ignore"` an `ignore_bins` and `"illegal"` an
	 * `illegal_bins` bin.
	 */
	kind: "bins" | "default" | "ignore" | "illegal";
	hits: number;
	/** Whether the bin has the `atLeast` hits its item needs. */
	covered: boolean;
}

/** Metadata for one simulation run recorded in a {@link CoverageDatabase}. */
export interface CoverageDbRun {
	name?: string;
	toolVersion?: string;
}

/** Portable, mergeable covergroup coverage database (IEEE 1800-2023 19.9). */
export interface CoverageDatabase {
	formatVersion: number;
	runs?: CoverageDbRun[];
	covergroups: CoverageDbGroup[];
}

/** One covergroup type stored in a {@link CoverageDatabase}. */
export interface CoverageDbGroup {
	name: string;
	/** Lossless 64-bit type key encoded as a decimal string (`"0"` matches by name). */
	key?: string | number;
	comment?: string;
	weight?: number;
	goal?: number;
	mergeInstances?: boolean;
	/** Whether type-level scoring uses merged `items` (e.g. after `$load_coverage_db`). */
	mergedTypeScoring?: boolean;
	samples?: number;
	items: CoverageDbItem[];
	instances?: CoverageDbInstance[];
}

/** Per-instance coverage stored in a {@link CoverageDbGroup}. */
export interface CoverageDbInstance {
	name: string;
	comment?: string;
	weight?: number;
	goal?: number;
	atLeast?: number;
	perInstance?: boolean;
	getInstCoverage?: boolean;
	samples?: number;
	items: CoverageDbItem[];
}

/** One crossed coverpoint axis in a {@link CoverageDbCrossShape}. */
export interface CoverageDbCrossDim {
	bins: string[];
	classes?: number[];
	classCount?: number;
}

/** Portable cross shape used to compute exact unions of automatic cross bins across runs. */
export interface CoverageDbCrossShape {
	dims: CoverageDbCrossDim[];
	automaticRuns?: [number, number][];
}

/** One coverpoint or cross stored in a {@link CoverageDatabase}. */
export interface CoverageDbItem {
	name: string;
	kind: "coverpoint" | "cross";
	id?: number;
	coverpoints?: string[];
	comment?: string;
	weight?: number;
	goal?: number;
	atLeast?: number;
	bins: CoverageDbBin[];
	autoBins?: CoverageDbBin[];
	autoBinTotal?: number;
	autoShapes?: CoverageDbCrossShape[];
}

/** One bin and its cumulative hit count in a {@link CoverageDatabase}. */
export interface CoverageDbBin {
	name: string;
	kind: "bins" | "default" | "ignore" | "illegal";
	hits: number;
}

/** Structural diff between two coverage databases. */
export interface CoverageDbDiff {
	baseCoverage: number;
	headCoverage: number;
	delta: number;
	covergroups: CoverageDbGroupDiff[];
}

/** Diff of a single covergroup between two coverage databases. */
export interface CoverageDbGroupDiff {
	name: string;
	baseCoverage: number | null;
	headCoverage: number | null;
	delta: number;
	items: CoverageDbItemDiff[];
}

/** Diff of a single coverpoint or cross between two coverage databases. */
export interface CoverageDbItemDiff {
	name: string;
	kind: "coverpoint" | "cross";
	baseCoverage: number | null;
	headCoverage: number | null;
	delta: number;
	newlyCovered: string[];
	newlyUncovered: string[];
}

export interface NativeSimulationHandle extends StringHeapAccess {
	addClock(eventId: number, period: number, initialDelay: number): void;
	schedule(eventId: number, time: number, value: number): void;
	runUntil(endTime: number): void;
	/**
	 * Advance until `endTime` taking at most `maxSteps` steps; `false` when
	 * the steps ran out first, at the time of the last step.
	 */
	runUntilBounded?(endTime: number, maxSteps: number): boolean;
	/**
	 * Report that the host wrote the shared memory: the next step settles the
	 * current time when a process may see the writes or an event signal
	 * changed.
	 */
	noteHostWrites?(): void;
	step(): number | null;
	time(): number;
	nextEventTime(): number | null;
	/** Whether a process requested the end of the simulation. */
	isFinished?(): boolean;
	/** Whether the last step or run returned early at `$stop`. */
	isStopped?(): boolean;
	evalComb(): void;
	dump(timestamp: number): void;
	dispose(): void;
	/** Save the design state, time, clocks and pending events. */
	checkpoint?(): NativeSimulationCheckpoint;
	/** Restore a checkpoint and settle combinational logic. */
	restore?(checkpoint: NativeSimulationCheckpoint): void;
	/** Save the state, time, clocks and pending events as state file bytes. */
	saveState?(): Uint8Array;
	/** Load state file bytes and settle combinational logic. */
	loadState?(bytes: Uint8Array): void;
	/** Registered periodic clocks, by event ID. */
	clockPeriods?(): { eventId: number; period: number }[];
	/** Continue the waveform in a new VCD file. */
	switchVcd?(path: string): void;
	/** Take the runtime events emitted since the last call. */
	drainRuntimeEvents?(): RuntimeEvent[];
	/** Fail runs and steps at a report of at least `severity`. */
	setFailOn?(severity: Severity | null): void;
	/** The covergroup coverage as of the last completed step. */
	coverage?(): CoverageReport;
	/** Export the portable, mergeable coverage database. */
	coverageDatabase?(): CoverageDatabase;
	/** Save the coverage database to `path`. */
	saveCoverageDb?(path: string): void;
	/** Load and merge a coverage database from `path`. */
	loadCoverageDb?(path: string): void;
	/** Load and merge an in-memory coverage database. */
	loadCoverageDatabase?(db: CoverageDatabase): void;
	/** Set the path saved automatically on simulation finish. */
	setCoverageDbName?(path: string): void;
}

/**
 * Union of both handle types for code that is handle-agnostic.
 * @internal
 */
export type NativeHandle = NativeSimulatorHandle | NativeSimulationHandle;

/**
 * Result returned by NAPI `create()`.
 * @internal
 */
export interface CreateResult<H extends NativeHandle = NativeHandle> {
	/** The simulator's internal memory buffer shared zero-copy. */
	readonly buffer: ArrayBuffer | SharedArrayBuffer;
	/** Per-signal byte layout within `buffer`. */
	readonly layout: Record<string, SignalLayout>;
	/** Event name → internal event ID mapping. */
	readonly events: Record<string, number>;
	/** Native control handle. */
	readonly handle: H;
	/** Full instance hierarchy (optional — present when NAPI provides it). */
	readonly hierarchy?: import("./napi-helpers.js").HierarchyNode;
	/** Analyzer warnings emitted during compilation. */
	readonly warnings?: string[];
}

// ---------------------------------------------------------------------------
// User-facing options
// ---------------------------------------------------------------------------

export interface SimulatorOptions {
	/** Enable 4-state (X) simulation. Default: false. */
	fourState?: boolean;
	/** Ordered SystemVerilog plusargs; the leading + is optional. */
	plusargs?: string[];
	/**
	 * Allow inferred latches in always_comb when no explicit inferred_latch
	 * diagnostic level is set. Project diagnostics take precedence. Default: false.
	 */
	allowInferredLatches?: boolean;
	/**
	 * Promote recoverable diagnostics (inferred latches and other
	 * compatibility fallbacks) from warnings to errors. Explicit per-code
	 * project diagnostics take precedence. Default: false.
	 */
	strict?: boolean;
	/** Path to write VCD waveform output. Mutually exclusive with `fst`. */
	vcd?: string;
	/**
	 * Path to write FST waveform output (compressed binary, read natively
	 * by GTKWave and Surfer). Mutually exclusive with `vcd`.
	 */
	fst?: string;
	/**
	 * Optimization level preset. Default: "O1".
	 * - "O0": No SIR optimizations (except TailCallSplit). Fast compilation.
	 * - "O1": All SIR optimizations enabled. Default.
	 * - "O2": O1 + dead store elimination (PreserveTopPorts).
	 */
	optLevel?: "O0" | "O1" | "O2";
	/**
	 * Per-pass overrides applied on top of `optLevel`.
	 * Each entry: "+sir:<pass_name>" to enable, "-sir:<pass_name>" to disable.
	 *
	 * Valid SIR passes: store_load_forwarding, hoist_common_branch_loads,
	 * bit_extract_peephole, optimize_blocks, split_wide_commits, commit_sinking,
	 * inline_commit_forwarding, eliminate_dead_working_stores, reschedule,
	 * coalesce_stores, gvn, concat_folding, xor_chain_folding, vectorize_concat,
	 * split_coalesced_stores, partial_forward, identity_store_bypass, if_conversion
	 * (small pure if/else diamonds of clocked processes become muxes), tail_call_split,
	 * derived_edge_units (generated units for the edges of gated and divided
	 * clocks; "-sir:derived_edge_units" walks their plans instead, which
	 * builds faster and ticks slower), partitioned_settle (settle only the
	 * partitions of the combinational logic whose inputs changed; off unless
	 * enabled with "+sir:partitioned_settle"), net_inlining (SystemVerilog
	 * designs built with a dead store policy: combinational nets the policy
	 * does not keep observable become part of the logic that reads them),
	 * scheduler_callees (a native image's compiled scheduler calls its larger
	 * bodies as functions of their own, which compile in parallel; on at
	 * every level, "-sir:scheduler_callees" inlines them), next_state_dag
	 * (schedule eligible two-state SystemVerilog registers from the
	 * combinational dataflow graph, enabled at O2)
	 *
	 * @example ["-sir:reschedule", "+sir:gvn"]
	 */
	passOverrides?: string[];
	/** Cranelift backend optimization level. Default: "speed". */
	craneliftOptLevel?: "none" | "speed" | "speedAndSize";
	/**
	 * Register allocator algorithm for the Cranelift backend. Default: "backtracking".
	 * - "backtracking": Slower compilation but generates better code with fewer spills.
	 * - "singlePass": Much faster compilation but generates code with more register spills.
	 */
	regallocAlgorithm?: "backtracking" | "singlePass";
	/**
	 * Enable alias analysis in the Cranelift egraph optimization pass. Default: true.
	 * Only effective when `craneliftOptLevel` is not "none".
	 */
	enableAliasAnalysis?: boolean;
	/**
	 * Enable the Cranelift IR verifier. Default: true.
	 * Disabling saves compile time at the cost of less validation.
	 */
	enableVerifier?: boolean;
	/** False-loop declarations to ignore during compilation. */
	falseLoops?: LoopBreak[];
	/** True-loop declarations with convergence limits. */
	trueLoops?: TrueLoopSpec[];
	/** Clock polarity. Default: "posedge". */
	clockType?: "posedge" | "negedge";
	/** Reset type. Default: "async_low". */
	resetType?: "async_high" | "async_low" | "sync_high" | "sync_low";
	/** Additional Veryl source to append to the main source code. */
	extraSource?: string;
	/** Top-level module parameter overrides. */
	parameters?: ParamOverride[];
	/**
	 * Dead store elimination policy. Default: "off".
	 * When `optLevel` is "O2", defaults to "preserveTopPorts" unless explicitly set.
	 */
	deadStorePolicy?: "off" | "preserveTopPorts" | "preserveAllPorts";
	/**
	 * Simulation threads, including the calling thread. Default: 1.
	 *
	 * With more than one thread, phases with enough independent work get
	 * lane-partitioned alternatives that run concurrently; each is kept only
	 * when it measures faster than its sequential version. Results are
	 * identical to sequential simulation. Use at most the number of physical
	 * cores.
	 */
	threads?: number;
	/**
	 * Compile threads: the SystemVerilog frontend, the SIR optimizer and
	 * native code generation compile independent modules and units on up to
	 * this many threads.
	 * The compiled program is the same for every count. These are not the
	 * simulation `threads`. Default: the available parallelism of the host.
	 */
	compileThreads?: number;
	/**
	 * Run tiered: execution starts on the interpreter immediately while the
	 * host's compiled tier is prepared on a background thread, and the
	 * simulation adopts it at the next safe point after compilation.
	 * Default: false (compile up front before the first tick).
	 *
	 * Honored by `Simulator.create`, `fromSource`, and `fromProject`;
	 * rejected by `fromFrontendArtifact`, the time-based `Simulation`
	 * factories, and addons without tiered support (e.g. WASM).
	 */
	tier?: boolean;
	/**
	 * With `tier`, enable automatic direct JIT selection (default true).
	 * Eligible single-threaded designs start on the direct interpreter on
	 * native x86-64 and AArch64 hosts, where the compiler can promote hot
	 * execution groups or the entire scheduler. Set `false` for whole-image
	 * tiering, whose adoption `tierCompiled()` reports.
	 */
	directJit?: boolean;
}

/** A parameter override for a top-level module parameter. */
export interface ParamOverride {
	name: string;
	value: number | bigint;
}

// ---------------------------------------------------------------------------
// Event handle (returned by Simulator.event())
// ---------------------------------------------------------------------------

/** A resolved event reference for use with `tick()`. */
export interface EventHandle {
	readonly name: string;
	readonly id: number;
}

/** A transition of a clock or reset signal. */
export type ClockEdge = "posedge" | "negedge";

// ---------------------------------------------------------------------------
// 4-state helpers
// ---------------------------------------------------------------------------

/** Sentinel representing all-X (unknown). X = (v=1, m=1) per bit. */
export const X = Symbol.for("veryl:X");

/** Sentinel representing all-Z (high-impedance). Z = (v=0, m=1) per bit. */
export const Z = Symbol.for("veryl:Z");

/**
 * A 4-state value with explicit bit-level mask.
 *
 * Encoding per bit:
 * - `(v=0, m=0)` → 0
 * - `(v=1, m=0)` → 1
 * - `(v=0, m=1)` → Z (high-impedance)
 * - `(v=1, m=1)` → X (unknown)
 */
export interface FourStateValue {
	readonly __fourState: true;
	readonly value: bigint;
	readonly mask: bigint;
}

/** Values assignable to a writable 4-state signal. */
export type FourStateSignalValue =
	bigint | typeof X | typeof Z | FourStateValue;

/**
 * Construct a 4-state value with explicit value and mask.
 *
 * Mask bits set to 1 with value=1 indicate X (unknown).
 * Mask bits set to 1 with value=0 indicate Z (high-impedance).
 */
export function FourState(
	value: number | bigint,
	mask: number | bigint,
): FourStateValue {
	return { __fourState: true, value: BigInt(value), mask: BigInt(mask) };
}

export function isFourStateValue(v: unknown): v is FourStateValue {
	return (
		typeof v === "object" &&
		v !== null &&
		(v as FourStateValue).__fourState === true
	);
}

// ---------------------------------------------------------------------------
// Simulation timeout error
// ---------------------------------------------------------------------------

/**
 * Thrown when a simulation helper exceeds its step budget.
 */
export class SimulationTimeoutError extends Error {
	readonly time: number;
	readonly steps: number;

	constructor(message: string, time: number, steps: number) {
		super(message);
		this.name = "SimulationTimeoutError";
		this.time = time;
		this.steps = steps;
	}
}

// ---------------------------------------------------------------------------
// Loop-break types (for Phase 3c)
// ---------------------------------------------------------------------------

/** Specifies a false-loop to ignore during compilation. */
export interface LoopBreak {
	from: string;
	to: string;
}

/** Specifies a true-loop with a convergence iteration limit. */
export interface TrueLoopSpec extends LoopBreak {
	maxIter: number;
}
