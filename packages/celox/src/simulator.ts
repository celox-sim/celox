import { withOwnedHandle } from "./handle-ownership.js";
/**
 * Event-based Simulator.
 *
 * Wraps a NativeSimulatorHandle and provides a high-level TypeScript API
 * for manually controlling clock edges via `tick()`.
 */

import { SimulatorCheckpoint } from "./checkpoint.js";
import { createDut, type DirtyState, readFourState } from "./dut.js";
import {
	buildNapiOpts,
	buildPortsFromLayout,
	filterHierarchyForDse,
	loadNativeAddon,
	parseHierarchyLayout,
	parseNapiLayout,
	recoverWasmFourStateLayout,
	wrapDirectSimulatorHandle,
} from "./napi-helpers.js";
import type {
	ClockEdge,
	CoverageDatabase,
	CoverageReport,
	CreateResult,
	EventHandle,
	FourStateValue,
	FrontendSimulatorHandle,
	ModuleDefinition,
	NativeSimulatorHandle,
	SignalLayout,
	SimulatorOptions,
	SourceFile,
} from "./types.js";
import { createWasmSimulatorBridge, isWasmHandle } from "./wasm-bridge.js";

/**
 * Placeholder for the NAPI binding's `createSimulator()`.
 * Stream B will provide the real implementation; until then tests can
 * inject a mock via `Simulator.create()` options or by replacing this
 * module.
 * @internal
 */
export type NativeCreateFn = (
	sources: ReadonlyArray<SourceFile>,
	moduleName: string,
	options: SimulatorOptions,
) => CreateResult<NativeSimulatorHandle>;

let _nativeCreate: NativeCreateFn | undefined;

const U32_MAX = 0xffff_ffff;

function assertU32(value: number, label: string): void {
	if (!Number.isInteger(value) || value < 0 || value > U32_MAX) {
		throw new RangeError(
			`${label} ${value} must be an integer between 0 and ${U32_MAX}`,
		);
	}
}

/**
 * Register the NAPI binding at module load time.
 * Called once by the package entry point after loading the native addon.
 * @internal
 */
export function setNativeSimulatorCreate(fn: NativeCreateFn): void {
	_nativeCreate = fn;
}

// ---------------------------------------------------------------------------
// Simulator
// ---------------------------------------------------------------------------

export class Simulator<P = Record<string, unknown>> {
	private readonly _handle: NativeSimulatorHandle;
	private readonly _dut: P;
	private readonly _events: Record<string, number>;
	private readonly _eventIds: ReadonlySet<number>;
	private readonly _defaultEventId: number;
	private readonly _state: DirtyState;
	private readonly _buffer: ArrayBuffer | SharedArrayBuffer;
	private readonly _layout: Record<string, SignalLayout>;
	private readonly _warnings: readonly string[];
	private _disposed = false;

	private constructor(
		handle: NativeSimulatorHandle,
		dut: P,
		events: Record<string, number>,
		state: DirtyState,
		buffer: ArrayBuffer | SharedArrayBuffer,
		layout: Record<string, SignalLayout>,
		warnings: string[],
	) {
		this._handle = handle;
		this._dut = dut;
		this._events = events;
		this._eventIds = new Set(Object.values(events));
		this._state = state;
		this._buffer = buffer;
		this._layout = layout;
		this._warnings = warnings;
		const keys = Object.keys(events);
		this._defaultEventId = keys.length > 0 ? events[keys[0]!]! : -1;
	}

	/**
	 * Create a Simulator for the given module.
	 *
	 * ```ts
	 * import { Adder } from "./generated/Adder.js";
	 * const sim = Simulator.create(Adder);
	 * ```
	 */
	static create<P>(
		module: ModuleDefinition<P>,
		options?: SimulatorOptions & {
			/** Override for testing — inject a mock NAPI create function. */
			__nativeCreate?: NativeCreateFn;
		},
	): Simulator<P> {
		const merged = { ...module.defaultOptions, ...options };

		// When the module was produced by the Vite plugin, delegate to fromProject()
		if (module.projectPath && !merged?.__nativeCreate) {
			return Simulator.fromProject<P>(module.projectPath, module.name, merged);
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

			// Always prefer NAPI-derived ports (from hierarchy) over module.ports.
			// module.ports has widths/arrayDims baked at generation time, which become
			// stale when parameters are overridden. hierarchy.ports reflects the actual
			// compiled layout, consistent with fromSource()/fromProject().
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

			return new Simulator<P>(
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
	 * Create a Simulator directly from Veryl source code.
	 *
	 * Automatically discovers ports from the NAPI layout — no
	 * `ModuleDefinition` needed.
	 *
	 * ```ts
	 * const sim = Simulator.fromSource<AdderPorts>(ADDER_SOURCE, "Adder");
	 * sim.dut.a = 100;
	 * sim.dut.b = 200;
	 * sim.tick();
	 * expect(sim.dut.sum).toBe(300);
	 * ```
	 */
	static fromSource<P = Record<string, unknown>>(
		source: string,
		top: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulator<P> {
		const addon = loadNativeAddon(options?.nativeAddonPath);
		if (options?.tier && !addon.NativeSimulatorHandle.newTiered) {
			throw new Error(
				"The loaded Celox native addon does not support tiered execution.",
			);
		}
		const napiOpts = buildNapiOpts(options);
		const raw = options?.tier
			? addon.NativeSimulatorHandle.newTiered!(
					[{ content: source, path: "" }],
					top,
					napiOpts,
				)
			: new addon.NativeSimulatorHandle(
					[{ content: source, path: "" }],
					top,
					napiOpts,
				);
		return withOwnedHandle(raw, () => {
			const isWasm = isWasmHandle(raw);

			const layout =
				isWasm && options?.fourState
					? recoverWasmFourStateLayout(parseNapiLayout(raw.layoutJson))
					: parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const rawHierarchy = parseHierarchyLayout(raw.hierarchyJson, events);
			const hierarchy = filterHierarchyForDse(
				rawHierarchy,
				options?.deadStorePolicy,
			);

			// When hierarchy is populated, use its signals for port detection.
			// When hierarchy is empty (e.g. WASM-compiled addon), fall back to
			// the flat layout signals which always have full signal info.
			const hasHierarchySignals = Object.keys(hierarchy.signals).length > 0;
			const ports = hasHierarchySignals
				? buildPortsFromLayout(hierarchy.signals, events)
				: buildPortsFromLayout(layout.signals, events);

			// Detect WASM-compiled addon and use the bridge
			let buf: ArrayBuffer | SharedArrayBuffer;
			let handle: NativeSimulatorHandle;
			if (isWasm) {
				const bridge = createWasmSimulatorBridge(raw);
				buf = bridge.sharedMemory.buffer;
				handle = bridge.handle;
			} else {
				buf = raw.sharedMemory().buffer;
				handle = wrapDirectSimulatorHandle(raw);
			}

			const state: DirtyState = { dirty: false };
			const dut = createDut<P>(
				buf,
				layout.forDut,
				ports,
				handle,
				state,
				hasHierarchySignals ? hierarchy : undefined,
			);

			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return new Simulator<P>(
				handle,
				dut,
				events,
				state,
				buf,
				layout.forDut,
				warnings,
			);
		});
	}

	/**
	 * Create a Simulator from a versioned artifact emitted by an external
	 * frontend built with `celox-frontend-sdk`.
	 */
	static fromFrontendArtifact<P = Record<string, unknown>>(
		artifactJson: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulator<P> {
		if (options?.tier) {
			throw new Error(
				"tiered execution is not supported for frontend artifact handles.",
			);
		}
		const addon = loadNativeAddon(options?.nativeAddonPath);
		const factory = addon.NativeSimulatorHandle.fromFrontendArtifact;
		if (!factory) {
			throw new Error(
				"The loaded Celox native addon does not support frontend artifacts.",
			);
		}
		const raw = factory.call(
			addon.NativeSimulatorHandle,
			artifactJson,
			buildNapiOpts(options),
		);
		return withOwnedHandle(raw, () =>
			Simulator.fromFrontendHandle<P>(raw, options),
		);
	}

	/**
	 * Wrap a raw simulator handle returned by a frontend-owned native or WASM
	 * addon.
	 *
	 * This is the adapter boundary for frontend packages. A frontend's public
	 * API can accept its own artifact type, call its native `fromMyArtifact`
	 * function, then pass the returned handle here. No Celox artifact JSON is
	 * involved.
	 */
	static fromFrontendHandle<P = Record<string, unknown>>(
		raw: FrontendSimulatorHandle,
		options?: Pick<SimulatorOptions, "deadStorePolicy">,
	): Simulator<P> {
		const isWasm = isWasmHandle(raw);
		// Frontend artifacts carry an exact state kind for every signal, including
		// clock/reset ports. Do not apply the legacy WASM type-kind inference here.
		const layout = parseNapiLayout(raw.layoutJson);
		const events: Record<string, number> = JSON.parse(raw.eventsJson);
		const hierarchy = filterHierarchyForDse(
			parseHierarchyLayout(raw.hierarchyJson, events),
			options?.deadStorePolicy,
		);
		const hasHierarchySignals = Object.keys(hierarchy.signals).length > 0;
		const ports = hasHierarchySignals
			? buildPortsFromLayout(hierarchy.signals, events)
			: buildPortsFromLayout(layout.signals, events);

		let buffer: ArrayBuffer | SharedArrayBuffer;
		let handle: NativeSimulatorHandle;
		if (isWasm) {
			const bridge = createWasmSimulatorBridge(raw);
			buffer = bridge.sharedMemory.buffer;
			handle = bridge.handle;
		} else {
			buffer = raw.sharedMemory().buffer;
			handle = wrapDirectSimulatorHandle(raw);
		}
		const state: DirtyState = { dirty: isWasm };
		const dut = createDut<P>(
			buffer,
			layout.forDut,
			ports,
			handle,
			state,
			hasHierarchySignals ? hierarchy : undefined,
		);
		const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");
		return new Simulator<P>(
			handle,
			dut,
			events,
			state,
			buffer,
			layout.forDut,
			warnings,
		);
	}

	/**
	 * Create a Simulator from a Veryl project directory.
	 *
	 * Searches upward from `projectPath` for `Veryl.toml`, gathers all
	 * `.veryl` source files, and builds the simulator using the project's
	 * clock/reset settings.
	 *
	 * ```ts
	 * const sim = Simulator.fromProject<MyPorts>("./my-project", "Top");
	 * ```
	 */
	static fromProject<P = Record<string, unknown>>(
		projectPath: string,
		top: string,
		options?: SimulatorOptions & { nativeAddonPath?: string },
	): Simulator<P> {
		const addon = loadNativeAddon(options?.nativeAddonPath);
		if (options?.tier && !addon.NativeSimulatorHandle.newTieredFromProject) {
			throw new Error(
				"The loaded Celox native addon does not support tiered execution.",
			);
		}
		const napiOpts = buildNapiOpts(options);
		const raw = options?.tier
			? addon.NativeSimulatorHandle.newTieredFromProject!(
					projectPath,
					top,
					napiOpts,
				)
			: addon.NativeSimulatorHandle.fromProject(projectPath, top, napiOpts);
		return withOwnedHandle(raw, () => {
			const isWasm = isWasmHandle(raw);

			const layout =
				isWasm && options?.fourState
					? recoverWasmFourStateLayout(parseNapiLayout(raw.layoutJson))
					: parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const rawHierarchy = parseHierarchyLayout(raw.hierarchyJson, events);
			const hierarchy = filterHierarchyForDse(
				rawHierarchy,
				options?.deadStorePolicy,
			);

			const hasHierarchySignals = Object.keys(hierarchy.signals).length > 0;
			const ports = hasHierarchySignals
				? buildPortsFromLayout(hierarchy.signals, events)
				: buildPortsFromLayout(layout.signals, events);

			// Detect WASM-compiled addon and use the bridge
			let buf: ArrayBuffer | SharedArrayBuffer;
			let handle: NativeSimulatorHandle;
			if (isWasm) {
				const bridge = createWasmSimulatorBridge(raw);
				buf = bridge.sharedMemory.buffer;
				handle = bridge.handle;
			} else {
				buf = raw.sharedMemory().buffer;
				handle = wrapDirectSimulatorHandle(raw);
			}

			const state: DirtyState = { dirty: false };
			const dut = createDut<P>(
				buf,
				layout.forDut,
				ports,
				handle,
				state,
				hasHierarchySignals ? hierarchy : undefined,
			);

			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return new Simulator<P>(
				handle,
				dut,
				events,
				state,
				buf,
				layout.forDut,
				warnings,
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
	 * Run clock periods of an event's signal.
	 *
	 * One tick is the event's active edge, then its inactive edge: every
	 * domain sensitive to either runs, including domains of the opposite edge
	 * and clocks derived from the signal, and the signal ends at its inactive
	 * level. See the execution semantics guide for the SystemVerilog this is
	 * equivalent to.
	 *
	 * A single numeric argument is the tick count for the default event. When a
	 * second argument is not `undefined`, a numeric first argument is treated as
	 * a raw event ID. Therefore, use `tick(id, 1)` to tick a raw event ID once.
	 * Prefer an `EventHandle` returned by `this.event()` when selecting an event.
	 * `tick(undefined, count)` ticks the default event.
	 *
	 * @param event  Optional event handle or known raw event ID. If omitted,
	 *               ticks the first (default) event.
	 * @param count  Number of ticks as an unsigned 32-bit integer. Zero evaluates
	 *               pending combinational logic without triggering an event.
	 *               Default: 1.
	 * @throws RangeError if the count or selected event ID is invalid, or if the
	 *         selected event ID is not known to this Simulator.
	 * @throws Error if a positive count uses the default event but the Simulator
	 *         has no events.
	 */
	tick(event?: EventHandle | number, count?: number): void;
	tick(count?: number): void;
	tick(eventOrCount?: EventHandle | number, count?: number): void {
		this.ensureAlive();

		let eventId: number;
		let ticks: number;
		let hasExplicitEvent = false;

		if (typeof eventOrCount === "object" && eventOrCount !== null) {
			// tick(eventHandle, count?)
			eventId = (eventOrCount as EventHandle).id;
			ticks = count ?? 1;
			hasExplicitEvent = true;
		} else if (typeof eventOrCount === "number") {
			if (count !== undefined) {
				// tick(rawEventId, count)
				eventId = eventOrCount;
				ticks = count;
				hasExplicitEvent = true;
			} else {
				// tick(count) — default event
				eventId = this._defaultEventId;
				ticks = eventOrCount;
			}
		} else {
			// tick() / tick(undefined, count) — default event
			eventId = this._defaultEventId;
			ticks = count ?? 1;
		}

		assertU32(ticks, "Tick count");
		if (hasExplicitEvent) {
			this.assertKnownEventId(eventId);
		} else if (ticks > 0) {
			if (this._eventIds.size === 0) {
				throw new Error("Simulator has no events to tick");
			}
			this.assertKnownEventId(eventId);
		}

		if (this._state.dirty) {
			this._handle.evalComb();
			this._state.dirty = false;
		}

		if (ticks === 1) {
			this._handle.tick(eventId);
		} else if (ticks > 1) {
			this._handle.tickN(eventId, ticks);
		}
	}

	/**
	 * Move a clock's signal to 1 and run every domain sensitive to that
	 * rising edge: its own domain when the edge is its active edge, clocks
	 * computed combinationally from it (sampling the state before the edge),
	 * and the domains the commit clocks in turn. The signal stays high; an
	 * edge to the level the signal already has does nothing.
	 *
	 * @param event  Event handle or known raw event ID. Defaults to the first
	 *               event.
	 */
	posedge(event?: EventHandle | number): void {
		this.edges([[this.resolveEventId(event), "posedge"]]);
	}

	/** Move a clock's signal to 0; see `posedge()`. */
	negedge(event?: EventHandle | number): void {
		this.edges([[this.resolveEventId(event), "negedge"]]);
	}

	/**
	 * The event's active edge: rising for a positive-edge clock or an
	 * active-high reset (including Veryl's `clock` under a `posedge` clock
	 * type), falling otherwise. See `posedge()`.
	 */
	activeEdge(event?: EventHandle | number): void {
		const id = this.resolveEventId(event);
		this.edges([[id, this.activeIsRising(id) ? "posedge" : "negedge"]]);
	}

	/** The edge opposite to the event's active edge. See `posedge()`. */
	inactiveEdge(event?: EventHandle | number): void {
		const id = this.resolveEventId(event);
		this.edges([[id, this.activeIsRising(id) ? "negedge" : "posedge"]]);
	}

	/**
	 * Move several event signals at one instant. Every domain sensitive to
	 * one of the edges evaluates against the state before them, then all of
	 * them commit, as coincident edges in hardware.
	 */
	edges(
		moves: ReadonlyArray<readonly [EventHandle | number, ClockEdge]>,
	): void {
		this.ensureAlive();
		const handle = this._handle;
		if (!handle.edges) {
			throw new Error("This simulator backend does not support explicit edges");
		}
		const ids: number[] = [];
		const rising: boolean[] = [];
		for (const [event, edge] of moves) {
			const id = typeof event === "number" ? event : event.id;
			this.assertKnownEventId(id);
			if (edge !== "posedge" && edge !== "negedge") {
				throw new RangeError(`Unknown clock edge '${String(edge)}'`);
			}
			ids.push(id);
			rising.push(edge === "posedge");
		}
		// The handle settles first only when needed, and leaves
		// combinational logic as it was when no domain ran and nothing
		// combinational reads the moved signals.
		this._state.dirty = !handle.edges(ids, rising, this._state.dirty);
	}

	private resolveEventId(event: EventHandle | number | undefined): number {
		this.ensureAlive();
		if (event === undefined) {
			if (this._eventIds.size === 0) {
				throw new Error("Simulator has no events");
			}
			return this._defaultEventId;
		}
		const id = typeof event === "number" ? event : event.id;
		this.assertKnownEventId(id);
		return id;
	}

	private activeIsRising(eventId: number): boolean {
		const handle = this._handle;
		if (!handle.activeEdgeIsRising) {
			throw new Error("This simulator backend does not support explicit edges");
		}
		return handle.activeEdgeIsRising(eventId);
	}

	/** Resolve an event name to a handle for use with `tick()`. */
	event(name: string): EventHandle {
		const id = this._events[name];
		if (id === undefined) {
			throw new Error(
				`Unknown event '${name}'. Available: ${Object.keys(this._events).join(", ")}`,
			);
		}
		return { name, id };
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
	 * Save the design state.
	 *
	 * The checkpoint can be restored any number of times, into this simulator
	 * or into another one created from the same design.
	 */
	checkpoint(): SimulatorCheckpoint {
		this.ensureAlive();
		if (!this._handle.checkpoint) {
			throw new Error("This simulator does not support checkpoints");
		}
		return new SimulatorCheckpoint(this._handle.checkpoint());
	}

	/**
	 * Return to the state saved in `checkpoint`.
	 *
	 * Throws if the checkpoint comes from another design. VCD output records
	 * the restored values as changes at the next `dump()`.
	 */
	restore(checkpoint: SimulatorCheckpoint): void {
		this.ensureAlive();
		if (!this._handle.restore) {
			throw new Error("This simulator does not support checkpoints");
		}
		this._handle.restore(checkpoint._native);
		this._state.dirty = false;
	}

	/**
	 * Finish the current VCD file and continue the waveform in a new file at
	 * `path`, whose timestamps start over. Use it to record a simulator rewound
	 * by `restore()` or `loadState()`: `dump()` rejects a timestamp earlier
	 * than the last one it wrote.
	 */
	switchVcd(path: string): void {
		this.ensureAlive();
		if (!this._handle.switchVcd) {
			throw new Error("This simulator does not support switching VCD files");
		}
		this._handle.switchVcd(path);
	}

	/**
	 * Save the value of every state object, by signal path, as state file
	 * bytes. Unlike a checkpoint, a state file loads into simulators built
	 * with another backend or optimization level, and can be written to disk.
	 */
	saveState(): Uint8Array {
		this.ensureAlive();
		if (!this._handle.saveState) {
			throw new Error("This simulator does not support state files");
		}
		const bytes = this._handle.saveState();
		this._state.dirty = false;
		return bytes;
	}

	/**
	 * Load state file bytes saved by `saveState()`, matching signals by path.
	 *
	 * Throws without changing anything if a register, memory or input of this
	 * design is missing from the file or has another width.
	 */
	loadState(bytes: Uint8Array): void {
		this.ensureAlive();
		if (!this._handle.loadState) {
			throw new Error("This simulator does not support state files");
		}
		this._handle.loadState(bytes);
		this._state.dirty = false;
	}

	/**
	 * Return the covergroup coverage of the simulator (IEEE 1800-2023 clause 19).
	 */
	coverage(): CoverageReport {
		this.ensureAlive();
		if (!this._handle.coverage) {
			throw new Error("This simulator does not support coverage reports");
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
			throw new Error("This simulator does not support coverage databases");
		}
		return this._handle.coverageDatabase();
	}

	/** Save the coverage database to `path` as pretty-printed JSON. */
	saveCoverageDb(path: string): void {
		this.ensureAlive();
		if (!this._handle.saveCoverageDb) {
			throw new Error("This simulator does not support coverage databases");
		}
		this._handle.saveCoverageDb(path);
	}

	/**
	 * Load a coverage database from `path` and merge its type-level coverage
	 * into this simulator (IEEE 1800-2023 19.9).
	 */
	loadCoverageDb(path: string): void {
		this.ensureAlive();
		if (!this._handle.loadCoverageDb) {
			throw new Error("This simulator does not support coverage databases");
		}
		this._handle.loadCoverageDb(path);
	}

	/**
	 * Merge an in-memory coverage database into this simulator's type-level
	 * coverage (IEEE 1800-2023 19.9).
	 */
	loadCoverageDatabase(db: CoverageDatabase): void {
		this.ensureAlive();
		if (!this._handle.loadCoverageDatabase) {
			throw new Error("This simulator does not support coverage databases");
		}
		this._handle.loadCoverageDatabase(db);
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

	private ensureAlive(): void {
		if (this._disposed) {
			throw new Error("Simulator has been disposed");
		}
	}

	private assertKnownEventId(eventId: number): void {
		assertU32(eventId, "Event ID");
		if (!this._eventIds.has(eventId)) {
			const available = [...this._eventIds].sort((a, b) => a - b).join(", ");
			throw new RangeError(
				`Unknown event ID ${eventId}. Available IDs: ${available || "(none)"}`,
			);
		}
	}
}
