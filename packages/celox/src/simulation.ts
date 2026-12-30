import { withOwnedHandle } from "./handle-ownership.js";
/**
 * Time-based Simulation.
 *
 * Wraps a NativeSimulationHandle and provides a high-level TypeScript API
 * for clock-driven simulation with automatic scheduling.
 */

import { SimulationCheckpoint } from "./checkpoint.js";
import { createDut, type DirtyState, readFourState } from "./dut.js";
import {
	buildNapiOpts,
	buildPortsFromLayout,
	filterHierarchyForDse,
	loadNativeAddon,
	parseHierarchyLayout,
	parseNapiLayout,
	wrapDirectSimulationHandle,
} from "./napi-helpers.js";
import type {
	CoverageDatabase,
	CoverageReport,
	CreateResult,
	FourStateValue,
	ModuleDefinition,
	NativeSimulationHandle,
	RuntimeEvent,
	Severity,
	SignalLayout,
	SimulatorOptions,
	SourceFile,
} from "./types.js";
import { SimulationTimeoutError } from "./types.js";
import { isWasmHandle } from "./wasm-bridge.js";

/**
 * Placeholder for the NAPI binding's `createSimulation()`.
 * Stream B will provide the real implementation.
 * @internal
 */
export type NativeCreateSimulationFn = (
	sources: ReadonlyArray<SourceFile>,
	moduleName: string,
	options: SimulatorOptions,
) => CreateResult<NativeSimulationHandle>;

let _nativeCreate: NativeCreateSimulationFn | undefined;

/**
 * Register the NAPI binding at module load time.
 * @internal
 */
export function setNativeSimulationCreate(fn: NativeCreateSimulationFn): void {
	_nativeCreate = fn;
}

// ---------------------------------------------------------------------------
// Simulation
// ---------------------------------------------------------------------------

export class Simulation<P = Record<string, unknown>> {
	private readonly _handle: NativeSimulationHandle;
	private readonly _dut: P;
	private readonly _events: Record<string, number>;
	private readonly _state: DirtyState;
	private readonly _buffer: ArrayBuffer | SharedArrayBuffer;
	private readonly _layout: Record<
		string,
		SignalLayout & { typeKind?: string; associatedClock?: string }
	>;
	private readonly _clocks = new Map<
		string,
		{ period: number; eventId: number }
	>();
	private readonly _defaultMaxSteps: number | undefined;
	private readonly _warnings: readonly string[];
	private _disposed = false;

	private constructor(
		handle: NativeSimulationHandle,
		dut: P,
		events: Record<string, number>,
		state: DirtyState,
		buffer: ArrayBuffer | SharedArrayBuffer,
		layout: Record<
			string,
			SignalLayout & { typeKind?: string; associatedClock?: string }
		>,
		warnings: string[],
		defaultMaxSteps?: number,
	) {
		this._handle = handle;
		this._dut = dut;
		this._events = events;
		this._state = state;
		this._buffer = buffer;
		this._layout = layout;
		this._warnings = warnings;
		this._defaultMaxSteps = defaultMaxSteps;
	}

	/**
	 * Create a Simulation for the given module.
	 *
	 * ```ts
	 * import { Top } from "./generated/Top.js";
	 * const sim = Simulation.create(Top);
	 * sim.addClock("clk", { period: 10 });
	 * ```
	 */
	static create<P>(
		module: ModuleDefinition<P>,
		options?: SimulatorOptions & {
			__nativeCreate?: NativeCreateSimulationFn;
		},
	): Simulation<P> {
		const merged = { ...module.defaultOptions, ...options };

		if (merged.tier) {
			throw new Error(
				"tiered execution is not supported for time-based Simulation handles.",
			);
		}

		// When the module was produced by the Vite plugin, delegate to fromProject()
		if (module.projectPath && !merged?.__nativeCreate) {
			return Simulation.fromProject<P>(module.projectPath, module.name, merged);
		}

		const createFn = merged?.__nativeCreate ?? _nativeCreate;
		if (!createFn) {
			throw new Error(
				"Native simulator binding not loaded. " +
					"Ensure @celox-sim/celox-napi is installed.",
			);
		}

		// Forward every public SimulatorOptions field so newly added options do not
		// require this factory to maintain a second allowlist. The create override is
		// test-only plumbing and must not cross the native factory boundary.
		const { __nativeCreate: _createOverride, ...nativeOptions } = merged;
		const result = createFn(module.sources, module.name, nativeOptions);
		return withOwnedHandle(result.handle, () => {
			const state: DirtyState = { dirty: false };

			// Always prefer NAPI-derived ports over module.ports (see simulator.ts).
			const hierarchy = result.hierarchy
				? filterHierarchyForDse(result.hierarchy, nativeOptions.deadStorePolicy)
				: undefined;
			const portDefs = hierarchy?.ports ?? module.ports;
			const dut = createDut<P>(
				result.buffer,
				result.layout,
				portDefs,
				result.handle,
				state,
				hierarchy,
			);

			return new Simulation<P>(
				result.handle,
				dut,
				result.events,
				state,
				result.buffer,
				result.layout,
				result.warnings ?? [],
			);
		});
	}

	/**
	 * Create a Simulation directly from Veryl source code.
	 *
	 * Automatically discovers ports from the NAPI layout — no
	 * `ModuleDefinition` needed.
	 *
	 * ```ts
	 * const sim = Simulation.fromSource<CounterPorts>(COUNTER_SOURCE, "Counter");
	 * sim.addClock("clk", { period: 10 });
	 * sim.runUntil(100);
	 * ```
	 */
	static fromSource<P = Record<string, unknown>>(
		source: string,
		top: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulation<P> {
		if (options?.tier) {
			throw new Error(
				"tiered execution is not supported for time-based Simulation handles.",
			);
		}
		const addon = loadNativeAddon(options?.nativeAddonPath);
		const napiOpts = buildNapiOpts(options);
		// WASM addon does not support time-based Simulation (no NativeSimulationHandle).
		// Check before attempting to construct the handle.
		if (!addon.NativeSimulationHandle) {
			throw new Error(
				"Simulation is not supported in WASM mode. " +
					"The WASM-compiled addon only supports event-based Simulator, not time-based Simulation. " +
					"Use Simulator.fromSource() instead.",
			);
		}

		const raw = new addon.NativeSimulationHandle(
			[{ content: source, path: "" }],
			top,
			napiOpts,
		);

		return withOwnedHandle(raw, () => {
			if (isWasmHandle(raw)) {
				throw new Error(
					"Simulation is not supported in WASM mode. " +
						"The WASM-compiled addon only supports event-based Simulator, not time-based Simulation. " +
						"Use Simulator.fromSource() instead.",
				);
			}

			const layout = parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const rawHierarchy = parseHierarchyLayout(raw.hierarchyJson, events);
			const hierarchy = filterHierarchyForDse(
				rawHierarchy,
				options?.deadStorePolicy,
			);

			const ports = buildPortsFromLayout(hierarchy.signals, events);

			const buf = raw.sharedMemory().buffer;

			const state: DirtyState = { dirty: false };
			const handle = wrapDirectSimulationHandle(raw);
			const dut = createDut<P>(
				buf,
				layout.forDut,
				ports,
				handle,
				state,
				hierarchy,
			);

			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return new Simulation<P>(
				handle,
				dut,
				events,
				state,
				buf,
				layout.signals,
				warnings,
			);
		});
	}

	/** Create a timed Simulation from an external frontend artifact. */
	static fromFrontendArtifact<P = Record<string, unknown>>(
		artifactJson: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulation<P> {
		if (options?.tier) {
			throw new Error(
				"tiered execution is not supported for time-based Simulation handles.",
			);
		}
		const addon = loadNativeAddon(options?.nativeAddonPath);
		const factory = addon.NativeSimulationHandle?.fromFrontendArtifact;
		if (!factory) {
			throw new Error(
				"The loaded Celox native addon does not support timed frontend artifacts.",
			);
		}
		const raw = factory.call(
			addon.NativeSimulationHandle,
			artifactJson,
			buildNapiOpts(options),
		);
		return withOwnedHandle(raw, () => {
			const layout = parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const hierarchy = filterHierarchyForDse(
				parseHierarchyLayout(raw.hierarchyJson, events),
				options?.deadStorePolicy,
			);
			const ports = buildPortsFromLayout(hierarchy.signals, events);
			const buffer = raw.sharedMemory().buffer;
			const handle = wrapDirectSimulationHandle(raw);
			const state: DirtyState = { dirty: false };
			const dut = createDut<P>(
				buffer,
				layout.forDut,
				ports,
				handle,
				state,
				hierarchy,
			);
			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");
			return new Simulation<P>(
				handle,
				dut,
				events,
				state,
				buffer,
				layout.signals,
				warnings,
			);
		});
	}

	/**
	 * Create a Simulation from a Veryl project directory.
	 *
	 * Searches upward from `projectPath` for `Veryl.toml`, gathers all
	 * `.veryl` source files, and builds the simulation using the project's
	 * clock/reset settings.
	 *
	 * ```ts
	 * const sim = Simulation.fromProject<MyPorts>("./my-project", "Top");
	 * sim.addClock("clk", { period: 10 });
	 * ```
	 */
	static fromProject<P = Record<string, unknown>>(
		projectPath: string,
		top: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulation<P> {
		if (options?.tier) {
			throw new Error(
				"tiered execution is not supported for time-based Simulation handles.",
			);
		}
		const addon = loadNativeAddon(options?.nativeAddonPath);
		const napiOpts = buildNapiOpts(options);

		// WASM addon does not support time-based Simulation (no NativeSimulationHandle).
		if (!addon.NativeSimulationHandle) {
			throw new Error(
				"Simulation is not supported in WASM mode. " +
					"The WASM-compiled addon only supports event-based Simulator, not time-based Simulation. " +
					"Use Simulator.fromProject() instead.",
			);
		}

		const raw = addon.NativeSimulationHandle.fromProject(
			projectPath,
			top,
			napiOpts,
		);

		return withOwnedHandle(raw, () => {
			if (isWasmHandle(raw)) {
				throw new Error(
					"Simulation is not supported in WASM mode. " +
						"The WASM-compiled addon only supports event-based Simulator, not time-based Simulation. " +
						"Use Simulator.fromProject() instead.",
				);
			}

			const layout = parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const rawHierarchy = parseHierarchyLayout(raw.hierarchyJson, events);
			const hierarchy = filterHierarchyForDse(
				rawHierarchy,
				options?.deadStorePolicy,
			);

			const ports = buildPortsFromLayout(hierarchy.signals, events);

			const buf = raw.sharedMemory().buffer;
			const defaultMaxSteps = raw.defaultMaxSteps ?? undefined;

			const state: DirtyState = { dirty: false };
			const handle = wrapDirectSimulationHandle(raw);
			const dut = createDut<P>(
				buf,
				layout.forDut,
				ports,
				handle,
				state,
				hierarchy,
			);

			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return new Simulation<P>(
				handle,
				dut,
				events,
				state,
				buf,
				layout.signals,
				warnings,
				defaultMaxSteps,
			);
		});
	}

	/** The DUT accessor object — read/write ports as plain properties. */
	get dut(): P {
		return this._dut;
	}

	/** Analyzer warnings emitted during compilation. */
	get warnings(): readonly string[] {
		return this._warnings;
	}

	/**
	 * Register a periodic clock.
	 *
	 * @param name    Clock event name (must match a `clock` port).
	 * @param opts    Full `period` in time units; 0/1 use the minimum period 2.
	 *               Optional `initialDelay` locates the first rising edge.
	 */
	addClock(
		name: string,
		opts: { period: number; initialDelay?: number },
	): void {
		this.ensureAlive();
		const eventId = this.resolveEvent(name);
		const period = opts.period === 0 || opts.period === 1 ? 2 : opts.period;
		this._handle.addClock(eventId, period, opts.initialDelay ?? 0);
		this._clocks.set(name, { period, eventId });
	}

	/**
	 * Schedule a one-shot value change for a signal.
	 *
	 * @param name  Event/signal name.
	 * @param opts  `time` — absolute time to apply; `value` — value to set.
	 */
	schedule(name: string, opts: { time: number; value: number }): void {
		this.ensureAlive();
		const eventId = this.resolveEvent(name);
		this._handle.schedule(eventId, opts.time, opts.value);
	}

	/**
	 * Run the simulation until the given time.
	 * Processes all scheduled events up to and including `endTime`.
	 *
	 * When `maxSteps` is provided, the Rust run loop takes at most that many
	 * steps and a `SimulationTimeoutError` is thrown if the budget is
	 * exhausted before reaching `endTime`. A design that executes `$stop`
	 * returns normally; use `isStopped()` to detect the suspension.
	 */
	runUntil(endTime: number, opts?: { maxSteps?: number }): void {
		this.ensureAlive();
		// A skipped run must preserve pending input changes for lazy evaluation.
		if (endTime < this._handle.time()) return;
		if (opts?.maxSteps == null) {
			this.noteHostWrites();
			this._handle.runUntil(endTime);
			this._state.dirty = false;
			return;
		}
		// Normalize zero-step budgets before interpreting the native result.
		const max = Math.max(0, Math.trunc(opts.maxSteps) || 0);
		if (!this._handle.runUntilBounded) {
			throw new Error("This simulation does not support bounded runs");
		}
		// Host writes are work of the current time, also at the target.
		this.noteHostWrites();
		if (this._handle.time() >= endTime) {
			// Nothing is due at the target: keep pending inputs for lazy
			// evaluation.
			const next = this._handle.nextEventTime();
			if (next == null || next > endTime) return;
		}
		const wasStopped = this.isStopped();
		if (!this._handle.runUntilBounded(endTime, max)) {
			if (max > 0) {
				// A resumed slot can stop or exhaust the budget before pending
				// host writes are consumed. Keep them eligible for lazy evaluation.
				if (!wasStopped) this._state.dirty = false;
				if (this.isStopped()) return;
			}
			throw new SimulationTimeoutError(
				`runUntil: exceeded ${max} steps at time ${this._handle.time()} (target ${endTime})`,
				this._handle.time(),
				max,
			);
		}
		this._state.dirty = false;
	}

	/**
	 * Advance to the next scheduled event.
	 *
	 * @returns The time of the processed event, or `null` if no events remain.
	 */
	step(): number | null {
		this.ensureAlive();
		this.noteHostWrites();
		const t = this._handle.step();
		this._state.dirty = false;
		return t;
	}

	/**
	 * Take the runtime events the design emitted since the last call, in
	 * emission order: `$display` and `$write` output, reports of severity
	 * tasks, `$finish` and `$stop`.
	 */
	drainRuntimeEvents(): RuntimeEvent[] {
		this.ensureAlive();
		if (!this._handle.drainRuntimeEvents) {
			throw new Error(
				"This simulation does not support draining runtime events",
			);
		}
		return this._handle.drainRuntimeEvents();
	}

	/**
	 * The covergroup coverage of the simulation (IEEE 1800-2023 clause 19)
	 * as of the last completed step: every covergroup type that has an
	 * instance, with its coverpoints, crosses, bins and hits, for the type
	 * and for each instance. Each call builds the report; reading it changes
	 * nothing and advances no time. A design without covergroups, any Veryl
	 * design included, reports coverage 100 and no covergroup.
	 *
	 * Counts are JavaScript numbers, exact up to `Number.MAX_SAFE_INTEGER`.
	 */
	coverage(): CoverageReport {
		this.ensureAlive();
		if (!this._handle.coverage) {
			throw new Error("This simulation does not support coverage reports");
		}
		return this._handle.coverage();
	}

	/**
	 * Export the portable, mergeable covergroup coverage database
	 * (`celox::CoverageDatabase`, IEEE 1800-2023 19.9).
	 */
	coverageDatabase(): CoverageDatabase {
		this.ensureAlive();
		if (!this._handle.coverageDatabase) {
			throw new Error("This simulation does not support coverage databases");
		}
		return this._handle.coverageDatabase();
	}

	/** Save the coverage database to `path` as pretty-printed JSON. */
	saveCoverageDb(path: string): void {
		this.ensureAlive();
		if (!this._handle.saveCoverageDb) {
			throw new Error("This simulation does not support coverage databases");
		}
		this._handle.saveCoverageDb(path);
	}

	/**
	 * Load a coverage database from `path` and merge its type-level coverage
	 * into this simulation (IEEE 1800-2023 19.9).
	 */
	loadCoverageDb(path: string): void {
		this.ensureAlive();
		if (!this._handle.loadCoverageDb) {
			throw new Error("This simulation does not support coverage databases");
		}
		this._handle.loadCoverageDb(path);
	}

	/**
	 * Merge an in-memory coverage database into this simulation's type-level
	 * coverage (IEEE 1800-2023 19.9).
	 */
	loadCoverageDatabase(db: CoverageDatabase): void {
		this.ensureAlive();
		if (!this._handle.loadCoverageDatabase) {
			throw new Error("This simulation does not support coverage databases");
		}
		this._handle.loadCoverageDatabase(db);
	}

	/**
	 * Configure the coverage database path saved automatically when the
	 * simulation finishes, as `$set_coverage_db_name` does (IEEE 1800-2023 19.9).
	 */
	setCoverageDbName(path: string): void {
		this.ensureAlive();
		if (!this._handle.setCoverageDbName) {
			throw new Error("This simulation does not support coverage databases");
		}
		this._handle.setCoverageDbName(path);
	}

	/**
	 * Make `runUntil()`, `step()` and the waits throw after the time step of
	 * the first report of at least `severity`, such as `"error"` for
	 * `$error` and failed assertions. While it is set, each report keeps the
	 * exact time it was issued at. `null` throws only at `$fatal`.
	 */
	setFailOn(severity: Severity | null): void {
		this.ensureAlive();
		if (!this._handle.setFailOn) {
			throw new Error("This simulation does not support failOn");
		}
		this._handle.setFailOn(severity);
	}

	/** Current simulation time. */
	time(): number {
		this.ensureAlive();
		return this._handle.time();
	}

	/**
	 * Peek at the time of the next scheduled event without advancing.
	 *
	 * @returns The time of the next event, or `null` if no events are scheduled.
	 */
	nextEventTime(): number | null {
		this.ensureAlive();
		this.noteHostWrites();
		return this._handle.nextEventTime();
	}

	/**
	 * Whether a process of the design requested the end of the simulation.
	 * Once it has, `step()` and `nextEventTime()` return `null`.
	 */
	isFinished(): boolean {
		this.ensureAlive();
		return this._handle.isFinished?.() ?? false;
	}

	/**
	 * Whether the last `step()` or `runUntil()` returned early because a
	 * process of the design executed `$stop`. The next call continues the
	 * simulation after the `$stop`.
	 */
	isStopped(): boolean {
		this.ensureAlive();
		return this._handle.isStopped?.() ?? false;
	}

	/**
	 * Step until `condition()` returns true.
	 *
	 * @returns The simulation time when the condition became true.
	 * @throws SimulationTimeoutError if `maxSteps` is exceeded.
	 */
	waitUntil(condition: () => boolean, opts?: { maxSteps?: number }): number {
		this.ensureAlive();
		const max = opts?.maxSteps ?? this._defaultMaxSteps ?? 100_000;
		let steps = 0;
		while (!condition()) {
			this.noteHostWrites();
			// An exhausted queue is a normal completion, even when the budget is
			// already spent. Preserve that behavior instead of reporting a timeout.
			if (steps >= max && this._handle.nextEventTime() != null) {
				throw new SimulationTimeoutError(
					`waitUntil: condition not met after ${max} steps at time ${this._handle.time()}`,
					this._handle.time(),
					steps,
				);
			}
			const t = this._handle.step();
			this._state.dirty = false;
			if (t == null) break;
			steps++;
		}
		return this._handle.time();
	}

	/**
	 * Wait for `count` rising edges of the given clock.
	 *
	 * Detects actual posedges by reading the clock signal directly from the
	 * shared buffer (clock ports are excluded from the DUT proxy). In a
	 * four-state simulation, a change from x or z to 1 and from 0 to x or z
	 * is a posedge too (IEEE 1800-2023 Table 9-2).
	 * The clock must have been registered via `addClock`.
	 *
	 * @returns The simulation time after the edges are observed.
	 * @throws SimulationTimeoutError if `maxSteps` is exceeded.
	 */
	waitForCycles(
		clock: string,
		count: number,
		opts?: { maxSteps?: number },
	): number {
		this.ensureAlive();
		if (!this._clocks.has(clock)) {
			throw new Error(
				`No clock registered for '${clock}'. Call addClock() first.`,
			);
		}
		const sig = this._layout[clock];
		if (!sig) {
			throw new Error(`No layout entry for clock '${clock}'.`);
		}
		const view = new DataView(this._buffer);
		// The level of the clock's LSB: 0, 1, or 2 plus the value bit for x
		// and z, whose mask plane follows the value plane.
		const maskOffset = sig.is4state ? sig.offset + sig.byteSize : -1;
		const readClk = () => {
			const value = view.getUint8(sig.offset) & 1;
			return maskOffset < 0
				? value
				: value | ((view.getUint8(maskOffset) & 1) << 1);
		};
		let prev = readClk();
		let remaining = count;
		return this.waitUntil(() => {
			const curr = readClk();
			if (prev !== 1 && curr !== 0 && (prev & curr & 2) === 0) remaining--;
			prev = curr;
			return remaining <= 0;
		}, opts);
	}

	/**
	 * Assert and release a reset signal.
	 *
	 * The active level is determined automatically from the Veryl type:
	 * - `reset` / `reset_async_high` / `reset_sync_high` → active-high (1)
	 * - `reset_async_low` / `reset_sync_low` → active-low (0)
	 *
	 * For sync resets (with an associated clock from FfDeclaration), advances
	 * `activeCycles` worth of the associated clock's period using `runUntil`.
	 * For async resets without an associated clock, `duration` must be specified.
	 * An explicit `duration` overrides cycle-based calculation for either type.
	 */
	reset(
		signal: string,
		opts?: { activeCycles?: number; duration?: number },
	): void {
		this.ensureAlive();
		const sig = this._layout[signal];
		if (!sig) {
			throw new Error(
				`Unknown port '${signal}'. Available: ${Object.keys(this._layout).join(", ")}`,
			);
		}
		const typeKind = sig.typeKind ?? "";
		if (!typeKind.startsWith("reset")) {
			throw new Error(
				`Port '${signal}' is not a reset signal (type_kind: '${typeKind}').`,
			);
		}
		const isActiveLow =
			typeKind === "reset_async_low" || typeKind === "reset_sync_low";
		const activeValue = isActiveLow ? 0n : 1n;
		const inactiveValue = isActiveLow ? 1n : 0n;
		const associatedClock = sig.associatedClock;
		const duration = opts?.duration;

		// Validate the execution strategy before changing DUT state. A rejected
		// reset call must not leave the signal asserted.
		let execution:
			| { kind: "duration"; duration: number }
			| { kind: "cycles"; clock: string; cycles: number };
		if (duration != null) {
			execution = { kind: "duration", duration };
		} else {
			if (!associatedClock) {
				throw new Error(
					`Reset '${signal}' has no associated clock. Specify opts.duration.`,
				);
			}
			if (!this._clocks.has(associatedClock)) {
				throw new Error(
					`No clock registered for '${associatedClock}'. Call addClock() first.`,
				);
			}
			execution = {
				kind: "cycles",
				clock: associatedClock,
				cycles: opts?.activeCycles ?? 2,
			};
		}

		const dut = this._dut as Record<string, unknown>;
		dut[signal] = activeValue;
		try {
			if (execution.kind === "duration") {
				// Explicit duration (works for both sync and async resets)
				this.runUntil(this.time() + execution.duration);
			} else {
				this.waitForCycles(execution.clock, execution.cycles);
			}
		} finally {
			// Releasing reset changes an input after the final timed step. Keep the
			// DUT dirty so the next output read observes the released state.
			dut[signal] = inactiveValue;
		}
	}

	/**
	 * Read the raw 4-state (value + mask) pair for the named port.
	 *
	 * Like an output read through `dut`, this evaluates combinational logic
	 * first when inputs changed since the last evaluation.
	 */
	fourState(portName: string): FourStateValue {
		this.ensureAlive();
		const sig = this._layout[portName];
		if (!sig) {
			throw new Error(
				`Unknown port '${portName}'. Available: ${Object.keys(this._layout).join(", ")}`,
			);
		}
		if (this._state.dirty && sig.direction !== "input") {
			this._handle.evalComb();
			this._state.dirty = false;
		}
		const [value, mask] = readFourState(this._buffer, sig);
		return { __fourState: true, value, mask };
	}

	/** Write current signal values to VCD at the given timestamp. */
	dump(timestamp: number): void {
		this.ensureAlive();
		this._handle.dump(timestamp);
	}

	/**
	 * Save the design state, simulation time, clocks and pending events.
	 *
	 * The checkpoint can be restored any number of times, into this simulation
	 * or into another one created from the same design.
	 */
	checkpoint(): SimulationCheckpoint {
		this.ensureAlive();
		if (!this._handle.checkpoint) {
			throw new Error("This simulation does not support checkpoints");
		}
		this.noteHostWrites();
		return new SimulationCheckpoint(this._handle.checkpoint());
	}

	/**
	 * Return to the state saved in `checkpoint`, including its simulation time.
	 *
	 * Throws if the checkpoint comes from another design, or if VCD output has
	 * already passed the checkpoint's time; call `switchVcd()` first then.
	 */
	restore(checkpoint: SimulationCheckpoint): void {
		this.ensureAlive();
		if (!this._handle.restore) {
			throw new Error("This simulation does not support checkpoints");
		}
		this._handle.restore(checkpoint._native);
		this.syncClocks();
		this._state.dirty = false;
		this._state.written = false;
	}

	/**
	 * Finish the current VCD file and continue the waveform in a new file at
	 * `path`, whose timestamps start over. Call it before `restore()` or
	 * `loadState()` returns to a time the current file has already passed.
	 */
	switchVcd(path: string): void {
		this.ensureAlive();
		if (!this._handle.switchVcd) {
			throw new Error("This simulation does not support switching VCD files");
		}
		this._handle.switchVcd(path);
	}

	/**
	 * Save the value of every state object, by signal path, together with the
	 * simulation time, clocks and pending events, as state file bytes.
	 */
	saveState(): Uint8Array {
		this.ensureAlive();
		if (!this._handle.saveState) {
			throw new Error("This simulation does not support state files");
		}
		this.noteHostWrites();
		const bytes = this._handle.saveState();
		this._state.dirty = false;
		return bytes;
	}

	/**
	 * Load state file bytes saved by `Simulation.saveState()`, including the
	 * simulation time, clocks and pending events.
	 *
	 * Throws without changing anything if the file does not match this design
	 * or was saved from a `Simulator`, or if VCD output has already passed the
	 * saved time; call `switchVcd()` first then.
	 */
	loadState(bytes: Uint8Array): void {
		this.ensureAlive();
		if (!this._handle.loadState) {
			throw new Error("This simulation does not support state files");
		}
		this._handle.loadState(bytes);
		this.syncClocks();
		this._state.dirty = false;
		this._state.written = false;
	}

	/** Release native resources. */
	dispose(): void {
		if (!this._disposed) {
			this._disposed = true;
			// Mark DUT state as disposed BEFORE freeing Rust memory to prevent
			// use-after-free through lingering DUT references.
			this._state.disposed = true;
			this._handle.dispose();
		}
	}

	// -----------------------------------------------------------------------
	// Internal
	// -----------------------------------------------------------------------

	/**
	 * Report the DUT's input writes to the timed scheduler, which settles the
	 * current time first when a process may see them or a clock changed.
	 */
	private noteHostWrites(): void {
		if (this._state.written) {
			this._state.written = false;
			this._handle.noteHostWrites?.();
		}
	}

	/** Rebuild the clock registry from the clocks the handle now runs. */
	private syncClocks(): void {
		const periods = this._handle.clockPeriods?.();
		if (!periods) return;
		const names = new Map<number, string>();
		for (const [name, id] of Object.entries(this._events)) {
			if (!names.has(id)) names.set(id, name);
		}
		this._clocks.clear();
		for (const { eventId, period } of periods) {
			const name = names.get(eventId);
			if (name !== undefined) this._clocks.set(name, { period, eventId });
		}
	}

	private resolveEvent(name: string): number {
		const id = this._events[name];
		if (id === undefined) {
			throw new Error(
				`Unknown event '${name}'. Available: ${Object.keys(this._events).join(", ")}`,
			);
		}
		return id;
	}

	private ensureAlive(): void {
		if (this._disposed) {
			throw new Error("Simulation has been disposed");
		}
	}
}
