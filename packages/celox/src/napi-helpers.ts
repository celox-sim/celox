import { withOwnedHandle } from "./handle-ownership.js";
import type { StringHeapAccess } from "./types.js";
import { bindStringHeap } from "./types.js";
/**
 * NAPI helper utilities for the @celox-sim/celox TypeScript runtime.
 *
 * Provides reusable functions for:
 *   - Loading the native addon
 *   - Parsing NAPI layout JSON into SignalLayout
 *   - Building PortInfo from NAPI layout (auto-detect ports)
 *   - Wrapping NAPI handles with zero-copy direct operations
 *   - Creating bridge functions for Simulator.create() / Simulation.create()
 */

import type { NativeCreateSimulationFn } from "./simulation.js";
import type { NativeCreateFn } from "./simulator.js";
import type {
	AssertionSite,
	CoverageDatabase,
	CoverageDbDiff,
	CoverageReport,
	CreateResult,
	FrontendSimulatorHandle,
	LoopBreak,
	NativeFrontendSimulatorHandle,
	NativeSimulationCheckpoint,
	NativeSimulationHandle,
	NativeSimulatorHandle,
	PortInfo,
	Report,
	RuntimeEvent,
	Severity,
	SignalLayout,
	SimulatorOptions,
	SourceFile,
	TrueLoopSpec,
} from "./types.js";
import { createWasmSimulatorBridge, isWasmHandle } from "./wasm-bridge.js";

// ---------------------------------------------------------------------------
// Raw NAPI handle shapes (what the .node addon actually exports)
// ---------------------------------------------------------------------------

export type RawNapiSimulatorHandle = FrontendSimulatorHandle;

export interface RawNapiSimulationHandle extends StringHeapAccess {
	readonly layoutJson: string;
	readonly eventsJson: string;
	readonly hierarchyJson: string;
	readonly warningsJson: string;
	readonly stableSize: number;
	readonly totalSize: number;
	readonly defaultMaxSteps: number | null;
	addClock(eventId: number, period: number, initialDelay: number): void;
	schedule(eventId: number, time: number, value: number): void;
	runUntil(endTime: number): void;
	runUntilBounded?(endTime: number, maxSteps: number): boolean;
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
	sharedMemory(): Uint8Array;
	checkpoint?(): NativeSimulationCheckpoint;
	restore?(checkpoint: NativeSimulationCheckpoint): void;
	saveState?(): Uint8Array;
	loadState?(bytes: Uint8Array): void;
	clockPeriods?(): { eventId: number; period: number }[];
	switchVcd?(path: string): void;
	drainRuntimeEvents?(): RawRuntimeEvent[];
	setFailOn?(severity: string | null): void;
	/** The coverage report as JSON (`celox::CoverageReport`). */
	coverageJson?(): string;
	/** The coverage database as JSON (`celox::CoverageDatabase`). */
	coverageDbJson?(): string;
	/** Save the coverage database to `path`. */
	saveCoverageDb?(path: string): void;
	/** Load and merge a coverage database from `path`. */
	loadCoverageDb?(path: string): void;
	/** Load and merge a coverage database from JSON. */
	loadCoverageDbJson?(json: string): void;
	/** Configure the auto-saved coverage database path. */
	setCoverageDbName?(path: string): void;
	dispose(): void;
}

/** A runtime event as the addon returns it: absent fields are null. */
export interface RawRuntimeEvent {
	kind: string;
	message?: Uint8Array | null;
	severity?: string | null;
	time?: number | null;
	scope?: string | null;
	file?: string | null;
	line?: number | null;
	assertion?: {
		label?: string | null;
		directive: string;
		deferral: string;
		outcome: string;
	} | null;
	count?: number | null;
}

/** Convert an addon event to a `RuntimeEvent`, dropping absent fields. */
export function runtimeEvent(raw: RawRuntimeEvent): RuntimeEvent {
	switch (raw.kind) {
		case "display":
		case "write":
			return { kind: raw.kind, message: raw.message ?? new Uint8Array() };
		case "finish":
		case "stop":
			return { kind: raw.kind };
		case "missed":
			return { kind: "missed", count: raw.count ?? 0 };
		case "report": {
			const report: Report = {
				kind: "report",
				severity: raw.severity as Severity,
				message: raw.message ?? new Uint8Array(),
			};
			if (raw.time != null) report.time = raw.time;
			if (raw.scope != null) report.scope = raw.scope;
			if (raw.file != null) report.file = raw.file;
			if (raw.line != null) report.line = raw.line;
			if (raw.assertion != null) {
				const assertion: AssertionSite = {
					directive: raw.assertion.directive as AssertionSite["directive"],
					deferral: raw.assertion.deferral as AssertionSite["deferral"],
					outcome: raw.assertion.outcome as AssertionSite["outcome"],
				};
				if (raw.assertion.label != null) assertion.label = raw.assertion.label;
				report.assertion = assertion;
			}
			return report;
		}
		default:
			throw new Error(`unknown runtime event kind \`${raw.kind}\``);
	}
}

export interface NapiFalseLoop {
	from: NapiSignalPath;
	to: NapiSignalPath;
}

export interface NapiTrueLoop {
	from: NapiSignalPath;
	to: NapiSignalPath;
	maxIter: number;
}

export interface NapiSignalPath {
	instancePath: NapiInstanceSegment[];
	varPath: string[];
}

export interface NapiInstanceSegment {
	name: string;
	index: number;
}

export interface NapiParamOverride {
	name: string;
	value: number;
}

export interface NapiOptions {
	plusargs?: string[];
	fourState?: boolean;
	allowInferredLatches?: boolean;
	strict?: boolean;
	vcd?: string;
	fst?: string;
	optLevel?: string;
	passOverrides?: string[];
	craneliftOptLevel?: string;
	regallocAlgorithm?: string;
	enableAliasAnalysis?: boolean;
	enableVerifier?: boolean;
	falseLoops?: NapiFalseLoop[];
	trueLoops?: NapiTrueLoop[];
	clockType?: string;
	resetType?: string;
	extraSource?: string;
	parameters?: NapiParamOverride[];
	deadStorePolicy?: string;
	threads?: number;
	compileThreads?: number;
	directJit?: boolean;
}

export interface NapiSourceFile {
	content: string;
	path: string;
}

export interface NapiAssertionResult {
	passed: boolean;
	/** Byte-exact HDL assertion output. Decode explicitly when text is needed. */
	message?: Uint8Array;
	file?: string;
	line?: number;
	column?: number;
}

export interface NapiTestResult {
	passed: boolean;
	assertions: NapiAssertionResult[];
	error?: string;
}

export interface NapiInjectedValue {
	name?: string;
	bits?: bigint;
	maskXz?: bigint;
	width?: number;
	stringValue?: string;
}

export interface NapiInjectedPort {
	name: string;
	direction: string;
	role?: string;
	width: number;
}

export interface NapiInjectedCall {
	instance: string;
	phase: string;
	method?: string;
	inputs: NapiInjectedValue[];
	params: NapiInjectedValue[];
	ports: NapiInjectedPort[];
	args: NapiInjectedValue[];
	cycle: bigint;
	time: bigint;
	seed: bigint;
	firedClock?: string;
	fourState: boolean;
}

export interface NapiInjectedResult {
	outputs?: NapiInjectedValue[];
	returnValue?: NapiInjectedValue;
	failures?: string[];
	logs?: string[];
	finish?: boolean;
}

export interface NapiInjectedComponent {
	name: string;
	manifest: string;
	handler(call: NapiInjectedCall): NapiInjectedResult;
}

export interface NapiInjectedManifest {
	name: string;
	manifest: string;
}

export interface RawNapiAddon {
	NativeSimulatorHandle: {
		new (
			sources: NapiSourceFile[],
			top: string,
			options?: NapiOptions,
		): RawNapiSimulatorHandle;
		fromProject(
			projectPath: string,
			top: string,
			options?: NapiOptions,
		): RawNapiSimulatorHandle;
		fromFrontendArtifact(
			artifactJson: string,
			options?: NapiOptions,
		): RawNapiSimulatorHandle;
		/**
		 * Create a tiered simulator: interprets immediately while the
		 * compiled tier is prepared on a background thread. Optional —
		 * absent on addons built before tiering was exposed.
		 */
		newTiered?(
			sources: NapiSourceFile[],
			top: string,
			options?: NapiOptions,
		): RawNapiSimulatorHandle;
		/**
		 * Tiered counterpart of `fromProject`. Optional — absent on addons
		 * built before tiering was exposed.
		 */
		newTieredFromProject?(
			projectPath: string,
			top: string,
			options?: NapiOptions,
		): RawNapiSimulatorHandle;
	};
	NativeSimulationHandle?: {
		new (
			sources: NapiSourceFile[],
			top: string,
			options?: NapiOptions,
		): RawNapiSimulationHandle;
		fromProject(
			projectPath: string,
			top: string,
			options?: NapiOptions,
		): RawNapiSimulationHandle;
		fromFrontendArtifact(
			artifactJson: string,
			options?: NapiOptions,
		): RawNapiSimulationHandle;
	};
	genTs(projectPath: string, components?: NapiInjectedManifest[]): string;
	genTsFromSource(
		sources: NapiSourceFile[],
		components?: NapiInjectedManifest[],
	): string;
	clearJitCache(): void;
	mergeCoverageDbsJson?(jsons: string[]): string;
	coverageDbToReportJson?(json: string): string;
	diffCoverageDbsJson?(baseJson: string, headJson: string): string;
	runTest(
		sources: NapiSourceFile[],
		top: string,
		options?: NapiOptions,
		components?: NapiInjectedComponent[],
	): NapiTestResult;
	runTestWithFrontendArtifact(
		artifactJson: string,
		sources: NapiSourceFile[],
		top: string,
		options?: NapiOptions,
		components?: NapiInjectedComponent[],
	): NapiTestResult;
	runTestFromProject(
		projectPath: string,
		top: string,
		options?: NapiOptions,
		components?: NapiInjectedComponent[],
	): NapiTestResult;
}

// ---------------------------------------------------------------------------
// Native addon loading
// ---------------------------------------------------------------------------

import { createRequire } from "node:module";

/**
 * Load the native NAPI addon.
 *
 * Resolution: `@celox-sim/celox-napi` package (works both in workspace dev
 * and when installed from npm — napi-rs generated index.js handles platform
 * detection). An explicit path can override this.
 *
 * @param addonPath  Explicit path to the `.node` file (overrides auto-detection).
 */
export function loadNativeAddon(addonPath?: string): RawNapiAddon {
	const require = createRequire(import.meta.url);

	if (addonPath) {
		return require(addonPath) as RawNapiAddon;
	}

	try {
		return require("@celox-sim/celox-napi") as RawNapiAddon;
	} catch (e) {
		throw new Error(
			`Failed to load NAPI addon from @celox-sim/celox-napi. ` +
				`Build it with: pnpm run build:napi`,
			{ cause: e },
		);
	}
}

// ---------------------------------------------------------------------------
// Signal path parsing
// ---------------------------------------------------------------------------

/**
 * Parse a signal path string into instance-path + var-path components.
 *
 * Format: `instanceSeg1.instanceSeg2:varSeg1.varSeg2`
 *   - `:` separates instance path from variable path
 *   - Without `:`, the whole string is the variable path
 *   - Instance segments may include `[N]` array indices
 *
 * Examples:
 *   - `"v"` → { instancePath: [], varPath: ["v"] }
 *   - `"p2:i"` → { instancePath: [{name:"p2",index:0}], varPath: ["i"] }
 *   - `"a.b[3]:x.y"` → { instancePath: [{name:"a",index:0},{name:"b",index:3}], varPath: ["x","y"] }
 */
export function parseSignalPath(path: string): NapiSignalPath {
	const colonIdx = path.indexOf(":");
	if (colonIdx < 0) {
		return { instancePath: [], varPath: path.split(".") };
	}

	const instPart = path.slice(0, colonIdx);
	const varPart = path.slice(colonIdx + 1);

	const instancePath: NapiInstanceSegment[] = [];
	if (instPart.length > 0) {
		for (const seg of instPart.split(".")) {
			const bracketIdx = seg.indexOf("[");
			if (bracketIdx >= 0) {
				const name = seg.slice(0, bracketIdx);
				const index = Number.parseInt(seg.slice(bracketIdx + 1, -1), 10);
				instancePath.push({ name, index });
			} else {
				instancePath.push({ name: seg, index: 0 });
			}
		}
	}

	return { instancePath, varPath: varPart.split(".") };
}

/**
 * Build NapiOptions from SimulatorOptions.
 * Returns `undefined` when no options are set (to skip the NAPI options arg).
 */
export function buildNapiOpts(
	options?: SimulatorOptions,
): NapiOptions | undefined {
	if (!options) return undefined;

	const napiOpts: NapiOptions = {};
	let hasOpt = false;

	if (options.plusargs) {
		napiOpts.plusargs = options.plusargs;
		hasOpt = true;
	}
	if (options.allowInferredLatches !== undefined) {
		napiOpts.allowInferredLatches = options.allowInferredLatches;
		hasOpt = true;
	}
	if (options.strict !== undefined) {
		napiOpts.strict = options.strict;
		hasOpt = true;
	}
	if (options.fourState) {
		napiOpts.fourState = options.fourState;
		hasOpt = true;
	}
	if (options.vcd) {
		napiOpts.vcd = options.vcd;
		hasOpt = true;
	}
	if (options.fst) {
		napiOpts.fst = options.fst;
		hasOpt = true;
	}
	if (options.optLevel) {
		napiOpts.optLevel = options.optLevel;
		hasOpt = true;
	}
	if (options.passOverrides && options.passOverrides.length > 0) {
		// Convert camelCase pass names to snake_case for NAPI
		napiOpts.passOverrides = options.passOverrides.map((s) => {
			// Pass through +/- prefix and sir: prefix as-is; the Rust side parses them.
			return s;
		});
		hasOpt = true;
	}
	if (options.falseLoops && options.falseLoops.length > 0) {
		napiOpts.falseLoops = options.falseLoops.map((lb: LoopBreak) => ({
			from: parseSignalPath(lb.from),
			to: parseSignalPath(lb.to),
		}));
		hasOpt = true;
	}
	if (options.trueLoops && options.trueLoops.length > 0) {
		napiOpts.trueLoops = options.trueLoops.map((tl: TrueLoopSpec) => ({
			from: parseSignalPath(tl.from),
			to: parseSignalPath(tl.to),
			maxIter: tl.maxIter,
		}));
		hasOpt = true;
	}
	if (options.clockType) {
		napiOpts.clockType = options.clockType;
		hasOpt = true;
	}
	if (options.resetType) {
		napiOpts.resetType = options.resetType;
		hasOpt = true;
	}
	if (options.extraSource) {
		napiOpts.extraSource = options.extraSource;
		hasOpt = true;
	}
	if (options.parameters && options.parameters.length > 0) {
		napiOpts.parameters = options.parameters.map((p) => ({
			name: p.name,
			value: typeof p.value === "bigint" ? Number(p.value) : p.value,
		}));
		hasOpt = true;
	}
	if (options.craneliftOptLevel) {
		const clMap: Record<string, string> = {
			none: "none",
			speed: "speed",
			speedAndSize: "speed_and_size",
		};
		napiOpts.craneliftOptLevel =
			clMap[options.craneliftOptLevel] ?? options.craneliftOptLevel;
		hasOpt = true;
	}
	if (options.regallocAlgorithm) {
		const raMap: Record<string, string> = {
			backtracking: "backtracking",
			singlePass: "single_pass",
		};
		napiOpts.regallocAlgorithm =
			raMap[options.regallocAlgorithm] ?? options.regallocAlgorithm;
		hasOpt = true;
	}
	if (options.enableAliasAnalysis != null) {
		napiOpts.enableAliasAnalysis = options.enableAliasAnalysis;
		hasOpt = true;
	}
	if (options.enableVerifier != null) {
		napiOpts.enableVerifier = options.enableVerifier;
		hasOpt = true;
	}
	if (options.deadStorePolicy && options.deadStorePolicy !== "off") {
		const map: Record<string, string> = {
			preserveTopPorts: "preserve_top_ports",
			preserveAllPorts: "preserve_all_ports",
		};
		napiOpts.deadStorePolicy =
			map[options.deadStorePolicy] ?? options.deadStorePolicy;
		hasOpt = true;
	}
	if (options.threads != null && options.threads !== 1) {
		napiOpts.threads = options.threads;
		hasOpt = true;
	}
	if (options.compileThreads != null) {
		napiOpts.compileThreads = options.compileThreads;
		hasOpt = true;
	}
	if (options.directJit === false) {
		napiOpts.directJit = false;
		hasOpt = true;
	}

	return hasOpt ? napiOpts : undefined;
}

// ---------------------------------------------------------------------------
// Layout parsing helpers
// ---------------------------------------------------------------------------

interface RawSignalLayout {
	offset: number;
	width: number;
	byte_size: number;
	is_4state: boolean;
	direction: string;
	type_kind: string;
	array_dims?: number[];
	array_element_stride?: number;
	array_plane_size?: number;
	associated_clock?: string;
}

/**
 * Parse the NAPI layout JSON into SignalLayout records.
 * Returns both the full layout (with type_kind for port detection) and
 * the storage layout used by the DUT accessors.
 */
export function parseNapiLayout(json: string): {
	signals: Record<
		string,
		SignalLayout & {
			typeKind: string;
			arrayDims?: number[];
			associatedClock?: string;
		}
	>;
	forDut: Record<string, SignalLayout>;
} {
	const raw: Record<string, RawSignalLayout> = JSON.parse(json);
	const signals: Record<
		string,
		SignalLayout & {
			typeKind: string;
			arrayDims?: number[];
			associatedClock?: string;
		}
	> = {};
	const forDut: Record<string, SignalLayout> = {};

	for (const [name, r] of Object.entries(raw)) {
		const sl: SignalLayout = {
			offset: r.offset,
			width: r.width,
			byteSize: r.byte_size > 0 ? r.byte_size : Math.ceil(r.width / 8),
			is4state: r.is_4state,
			direction: r.direction as SignalLayout["direction"],
			arrayElementStride: r.array_element_stride,
			arrayPlaneSize: r.array_plane_size,
		};
		const entry: SignalLayout & {
			typeKind: string;
			arrayDims?: number[];
			associatedClock?: string;
		} = {
			...sl,
			typeKind: r.type_kind,
		};
		if (r.array_dims && r.array_dims.length > 0) {
			entry.arrayDims = r.array_dims;
		}
		if (r.associated_clock) {
			entry.associatedClock = r.associated_clock;
		}
		signals[name] = entry;
		forDut[name] = r.type_kind === "string" ? entry : sl;
	}

	return { signals, forDut };
}

/**
 * Recover 4-state flags for wasm32 layout JSON emitted by older addons.
 *
 * Older wasm artifacts reported `is_4state: false` for every signal even when
 * the simulator was created with `fourState: true`. In that case, infer the
 * flag from `typeKind` so JS-side DUT access continues to work.
 */
export function recoverWasmFourStateLayout(layout: {
	signals: Record<
		string,
		SignalLayout & {
			typeKind: string;
			arrayDims?: number[];
			associatedClock?: string;
		}
	>;
	forDut: Record<string, SignalLayout>;
}): {
	signals: Record<
		string,
		SignalLayout & {
			typeKind: string;
			arrayDims?: number[];
			associatedClock?: string;
		}
	>;
	forDut: Record<string, SignalLayout>;
} {
	const signals = Object.fromEntries(
		Object.entries(layout.signals).map(([name, sig]) => {
			const inferred =
				sig.is4state ||
				(sig.typeKind !== "bit" &&
					sig.typeKind !== "other" &&
					sig.typeKind !== "string");
			return [name, { ...sig, is4state: inferred }];
		}),
	) as typeof layout.signals;

	const forDut = Object.fromEntries(
		Object.entries(layout.forDut).map(([name, sig]) => [
			name,
			{ ...sig, is4state: signals[name]?.is4state ?? sig.is4state },
		]),
	) as typeof layout.forDut;

	return { signals, forDut };
}

/**
 * Build PortInfo records from the NAPI layout signals.
 * This auto-detects port metadata so users don't need to hand-write ModuleDefinition.
 *
 * Hierarchical signal names (e.g. "bus.data", "bus.valid" from an interface port)
 * are grouped into a nested PortInfo with an `interface` map so that createDut can
 * expose them as `dut.bus.data` and `dut.bus.valid`.
 */
export function buildPortsFromLayout(
	signals: Record<
		string,
		SignalLayout & { typeKind: string; arrayDims?: number[] }
	>,
	_events: Record<string, number>,
): Record<string, PortInfo> {
	// Step 1: Build flat PortInfo for every signal name
	const flat = Object.create(null) as Record<string, PortInfo>;

	for (const [name, sig] of Object.entries(signals)) {
		const typeKind = sig.typeKind;
		let portType: PortInfo["type"];
		if (typeKind === "clock") {
			portType = "clock";
		} else if (typeKind.startsWith("reset")) {
			portType = "reset";
		} else if (typeKind === "bit" || typeKind === "string") {
			portType = typeKind;
		} else {
			portType = "logic";
		}

		const port: PortInfo = {
			direction: sig.direction,
			type: portType,
			width: sig.width,
			is4state: sig.is4state,
		};
		if (sig.arrayDims && sig.arrayDims.length > 0) {
			(port as { arrayDims: readonly number[] }).arrayDims = sig.arrayDims;
		}
		flat[name] = port;
	}

	// Step 2: Group hierarchical signals (e.g. "bus.data") into nested PortInfo.
	// Veryl interface ports are exactly one level deep, so "bus.data" → parent "bus",
	// member "data". The parent entry receives an `interface` map of its members;
	// the flat layout keys are kept as-is so createNestedDut can look them up.
	const ports = Object.create(null) as Record<string, PortInfo>;
	const ifMaps = new Map<string, Record<string, PortInfo>>();

	for (const [name, port] of Object.entries(flat)) {
		const dotIdx = name.indexOf(".");
		if (dotIdx < 0) {
			ports[name] = port;
			continue;
		}
		// Hierarchical signal: first segment is the interface port name
		const parentName = name.slice(0, dotIdx);
		const memberName = name.slice(dotIdx + 1);
		if (!ifMaps.has(parentName)) {
			const ifMap = Object.create(null) as Record<string, PortInfo>;
			ifMaps.set(parentName, ifMap);
			ports[parentName] = {
				direction: "inout",
				type: "logic",
				width: 0,
				interface: ifMap,
			};
		}
		ifMaps.get(parentName)![memberName] = port;
	}

	return ports;
}

// ---------------------------------------------------------------------------
// Hierarchy layout
// ---------------------------------------------------------------------------

export interface HierarchyNode {
	moduleName: string;
	/** Index of this instance under its name (instance array element index). */
	index?: number;
	/** Whether the name takes an index, even for a single instance. */
	indexed?: boolean;
	signals: Record<
		string,
		SignalLayout & { typeKind: string; arrayDims?: number[] }
	>;
	forDut: Record<string, SignalLayout>;
	ports: Record<string, PortInfo>;
	children: Record<string, HierarchyNode[]>;
}

interface RawHierarchyNode {
	module_name: string;
	index?: number;
	indexed?: boolean;
	signals: Record<string, RawSignalLayout>;
	children: Record<string, RawHierarchyNode[]>;
}

/**
 * Parse the hierarchy JSON from NAPI into a HierarchyNode tree.
 * Converts snake_case keys to camelCase and auto-detects ports.
 */
export function parseHierarchyLayout(
	json: string,
	events: Record<string, number>,
): HierarchyNode {
	const raw: RawHierarchyNode = JSON.parse(json);

	// WASM-compiled addon may return an empty object `{}` for hierarchy.
	// Treat it as an empty hierarchy node.
	if (!raw.signals && !raw.module_name) {
		return {
			moduleName: "",
			signals: {},
			forDut: {},
			ports: {},
			children: {},
		};
	}

	return convertHierarchyNode(raw, events);
}

function convertHierarchyNode(
	raw: RawHierarchyNode,
	events: Record<string, number>,
): HierarchyNode {
	const signals: Record<
		string,
		SignalLayout & { typeKind: string; arrayDims?: number[] }
	> = {};
	const forDut: Record<string, SignalLayout> = {};

	for (const [name, r] of Object.entries(raw.signals)) {
		const sl: SignalLayout = {
			offset: r.offset,
			width: r.width,
			byteSize: r.byte_size > 0 ? r.byte_size : Math.ceil(r.width / 8),
			is4state: r.is_4state,
			direction: r.direction as SignalLayout["direction"],
			arrayElementStride: r.array_element_stride,
			arrayPlaneSize: r.array_plane_size,
		};
		const entry: SignalLayout & { typeKind: string; arrayDims?: number[] } = {
			...sl,
			typeKind: r.type_kind,
		};
		if (r.array_dims && r.array_dims.length > 0) {
			entry.arrayDims = r.array_dims;
		}
		signals[name] = entry;
		forDut[name] = r.type_kind === "string" ? entry : sl;
	}

	const ports = buildPortsFromLayout(signals, events);

	const children: Record<string, HierarchyNode[]> = {};
	for (const [name, instances] of Object.entries(raw.children)) {
		children[name] = instances.map((inst) =>
			convertHierarchyNode(inst, events),
		);
	}

	return {
		moduleName: raw.module_name,
		index: raw.index,
		indexed: raw.indexed,
		signals,
		forDut,
		ports,
		children,
	};
}

/**
 * Filter a hierarchy tree based on the dead store elimination policy.
 *
 * - `"off"` / undefined → full hierarchy (no filtering)
 * - `"preserveTopPorts"` → strip children (only top-module ports survive DSE)
 * - `"preserveAllPorts"` → hierarchy intact (all instance ports survive DSE)
 */
export function filterHierarchyForDse(
	hierarchy: HierarchyNode,
	policy?: "off" | "preserveTopPorts" | "preserveAllPorts",
): HierarchyNode {
	if (!policy || policy === "off") return hierarchy;
	if (policy === "preserveTopPorts") return { ...hierarchy, children: {} };
	// "preserveAllPorts" — hierarchy intact, Rust-side ensures only ports survive
	return hierarchy;
}

// ---------------------------------------------------------------------------
// Handle wrapping — zero-copy direct operations
// ---------------------------------------------------------------------------

/**
 * Wrap a raw NAPI simulator handle with direct (zero-copy) operations.
 * The buffer is shared between JS and Rust — no copies per tick.
 */
export function wrapDirectSimulatorHandle(
	raw: NativeFrontendSimulatorHandle,
): NativeSimulatorHandle {
	return {
		...bindStringHeap(raw),
		tick(eventId: number): void {
			raw.tick(eventId);
		},
		tickN(eventId: number, count: number): void {
			raw.tickN(eventId, count);
		},
		...(raw.edges && raw.activeEdgeIsRising
			? {
					edges: raw.edges.bind(raw),
					activeEdgeIsRising: raw.activeEdgeIsRising.bind(raw),
				}
			: {}),
		evalComb(): void {
			raw.evalComb();
		},
		dump(timestamp: number): void {
			raw.dump(timestamp);
		},
		dispose(): void {
			raw.dispose();
		},
		tierCompiled(): boolean | null {
			const value = (raw as { tierCompiled?: boolean | null | undefined })
				.tierCompiled;
			return value ?? null;
		},
		...(raw.checkpoint && raw.restore
			? {
					checkpoint: () => raw.checkpoint!(),
					restore: (checkpoint) => raw.restore!(checkpoint),
				}
			: {}),
		...(raw.saveState && raw.loadState
			? {
					saveState: () => raw.saveState!(),
					loadState: (bytes) => raw.loadState!(bytes),
				}
			: {}),
		...(raw.switchVcd
			? { switchVcd: (path: string) => raw.switchVcd!(path) }
			: {}),
		...(raw.coverageJson
			? {
					coverage: (): CoverageReport =>
						JSON.parse(raw.coverageJson!()) as CoverageReport,
				}
			: {}),
		...(raw.coverageDbJson
			? {
					coverageDatabase: (): CoverageDatabase =>
						JSON.parse(raw.coverageDbJson!()) as CoverageDatabase,
				}
			: {}),
		...(raw.saveCoverageDb
			? { saveCoverageDb: (path: string) => raw.saveCoverageDb!(path) }
			: {}),
		...(raw.loadCoverageDb
			? { loadCoverageDb: (path: string) => raw.loadCoverageDb!(path) }
			: {}),
		...(raw.loadCoverageDbJson
			? {
					loadCoverageDatabase: (db: CoverageDatabase) =>
						raw.loadCoverageDbJson!(JSON.stringify(db)),
				}
			: {}),
	};
}

/**
 * Wrap a raw NAPI simulation handle with direct (zero-copy) operations.
 */
export function wrapDirectSimulationHandle(
	raw: RawNapiSimulationHandle,
): NativeSimulationHandle {
	return {
		...bindStringHeap(raw),
		addClock(eventId: number, period: number, initialDelay: number): void {
			raw.addClock(eventId, period, initialDelay);
		},
		schedule(eventId: number, time: number, value: number): void {
			raw.schedule(eventId, time, value);
		},
		runUntil(endTime: number): void {
			raw.runUntil(endTime);
		},
		runUntilBounded(endTime: number, maxSteps: number): boolean {
			if (!raw.runUntilBounded) {
				throw new Error("This simulation does not support bounded runs");
			}
			return raw.runUntilBounded(endTime, maxSteps);
		},
		noteHostWrites(): void {
			raw.noteHostWrites?.();
		},
		step(): number | null {
			return raw.step();
		},
		time(): number {
			return raw.time();
		},
		nextEventTime(): number | null {
			return raw.nextEventTime();
		},
		evalComb(): void {
			raw.evalComb();
		},
		dump(timestamp: number): void {
			raw.dump(timestamp);
		},
		dispose(): void {
			raw.dispose();
		},
		...(raw.checkpoint && raw.restore
			? {
					checkpoint: () => raw.checkpoint!(),
					restore: (checkpoint) => raw.restore!(checkpoint),
				}
			: {}),
		...(raw.saveState && raw.loadState
			? {
					saveState: () => raw.saveState!(),
					loadState: (bytes) => raw.loadState!(bytes),
				}
			: {}),
		...(raw.switchVcd
			? { switchVcd: (path: string) => raw.switchVcd!(path) }
			: {}),
		...(raw.clockPeriods ? { clockPeriods: () => raw.clockPeriods!() } : {}),
		...(raw.isFinished ? { isFinished: () => raw.isFinished!() } : {}),
		...(raw.isStopped ? { isStopped: () => raw.isStopped!() } : {}),
		...(raw.drainRuntimeEvents
			? {
					drainRuntimeEvents: () => raw.drainRuntimeEvents!().map(runtimeEvent),
				}
			: {}),
		...(raw.setFailOn
			? { setFailOn: (severity: Severity | null) => raw.setFailOn!(severity) }
			: {}),
		...(raw.coverageJson
			? {
					coverage: (): CoverageReport =>
						JSON.parse(raw.coverageJson!()) as CoverageReport,
				}
			: {}),
		...(raw.coverageDbJson
			? {
					coverageDatabase: (): CoverageDatabase =>
						JSON.parse(raw.coverageDbJson!()) as CoverageDatabase,
				}
			: {}),
		...(raw.saveCoverageDb
			? { saveCoverageDb: (path: string) => raw.saveCoverageDb!(path) }
			: {}),
		...(raw.loadCoverageDb
			? { loadCoverageDb: (path: string) => raw.loadCoverageDb!(path) }
			: {}),
		...(raw.loadCoverageDbJson
			? {
					loadCoverageDatabase: (db: CoverageDatabase) =>
						raw.loadCoverageDbJson!(JSON.stringify(db)),
				}
			: {}),
		...(raw.setCoverageDbName
			? { setCoverageDbName: (path: string) => raw.setCoverageDbName!(path) }
			: {}),
	};
}

// ---------------------------------------------------------------------------
// Simulator bridge (used by Simulator.create())
// ---------------------------------------------------------------------------

/**
 * Create a `NativeCreateFn` from a raw NAPI addon, suitable for
 * `Simulator.create(module, { __nativeCreate: ... })`.
 */
export function createSimulatorBridge(addon: RawNapiAddon): NativeCreateFn {
	return (
		sources: ReadonlyArray<SourceFile>,
		moduleName: string,
		options: SimulatorOptions,
	): CreateResult<NativeSimulatorHandle> => {
		const napiOpts = buildNapiOpts(options);
		const napiSources = sources.map((s) => ({
			content: s.content,
			path: s.path,
		}));
		const handleCtor = addon.NativeSimulatorHandle;
		if (options.tier && !handleCtor.newTiered) {
			throw new Error(
				"The loaded Celox native addon does not support tiered execution.",
			);
		}
		const raw = options.tier
			? handleCtor.newTiered!(napiSources, moduleName, napiOpts)
			: new handleCtor(napiSources, moduleName, napiOpts);
		return withOwnedHandle(raw, () => {
			const { signals, forDut: layout } = parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const hierarchy = parseHierarchyLayout(raw.hierarchyJson, events);

			// Detect WASM-compiled addon and use the bridge
			let buf: ArrayBuffer | SharedArrayBuffer;
			let handle: NativeSimulatorHandle;
			if (isWasmHandle(raw)) {
				// WASI supplies a flat layout instead of a hierarchy.
				if (!hierarchy.moduleName) {
					Object.assign(hierarchy.ports, buildPortsFromLayout(signals, events));
				}
				const bridge = createWasmSimulatorBridge(raw);
				buf = bridge.sharedMemory.buffer;
				handle = bridge.handle;
			} else {
				buf = raw.sharedMemory().buffer;
				handle = wrapDirectSimulatorHandle(raw);
			}

			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return { buffer: buf, layout, events, handle, hierarchy, warnings };
		});
	};
}

/**
 * Create a `NativeCreateSimulationFn` from a raw NAPI addon, suitable for
 * `Simulation.create(module, { __nativeCreate: ... })`.
 */
export function createSimulationBridge(
	addon: RawNapiAddon,
): NativeCreateSimulationFn {
	return (
		sources: ReadonlyArray<SourceFile>,
		moduleName: string,
		options: SimulatorOptions,
	): CreateResult<NativeSimulationHandle> => {
		// WASM addon does not export NativeSimulationHandle
		if (!addon.NativeSimulationHandle) {
			throw new Error(
				"Simulation is not supported in WASM mode. " +
					"The WASM-compiled addon only supports event-based Simulator, not time-based Simulation.",
			);
		}

		const napiOpts = buildNapiOpts(options);
		const napiSources = sources.map((s) => ({
			content: s.content,
			path: s.path,
		}));
		const raw = new addon.NativeSimulationHandle(
			napiSources,
			moduleName,
			napiOpts,
		);

		return withOwnedHandle(raw, () => {
			const { forDut: layout } = parseNapiLayout(raw.layoutJson);
			const events: Record<string, number> = JSON.parse(raw.eventsJson);
			const hierarchy = parseHierarchyLayout(raw.hierarchyJson, events);

			const buf = raw.sharedMemory().buffer;
			const handle = wrapDirectSimulationHandle(raw);
			const warnings: string[] = JSON.parse(raw.warningsJson ?? "[]");

			return { buffer: buf, layout, events, handle, hierarchy, warnings };
		});
	};
}

/**
 * Clear the process-global JIT compilation cache.
 *
 * Call this when source files have changed and cached compiled code
 * may be stale (e.g. during HMR or between benchmark iterations).
 */
export function clearJitCache(addon: RawNapiAddon): void {
	addon.clearJitCache();
}

/** Merge multiple {@link CoverageDatabase} objects into one using the native addon. */
export function mergeCoverageDatabases(
	dbs: ReadonlyArray<CoverageDatabase>,
	addon: RawNapiAddon = loadNativeAddon(),
): CoverageDatabase {
	if (!addon.mergeCoverageDbsJson) {
		throw new Error("The native addon does not support coverage databases");
	}
	return JSON.parse(
		addon.mergeCoverageDbsJson(dbs.map((db) => JSON.stringify(db))),
	) as CoverageDatabase;
}

/** Convert a {@link CoverageDatabase} into a {@link CoverageReport} using the native addon. */
export function coverageDatabaseToReport(
	db: CoverageDatabase,
	addon: RawNapiAddon = loadNativeAddon(),
): CoverageReport {
	if (!addon.coverageDbToReportJson) {
		throw new Error("The native addon does not support coverage databases");
	}
	return JSON.parse(
		addon.coverageDbToReportJson(JSON.stringify(db)),
	) as CoverageReport;
}

/** Compare two {@link CoverageDatabase} objects (`base` -> `head`) using the native addon. */
export function diffCoverageDatabases(
	base: CoverageDatabase,
	head: CoverageDatabase,
	addon: RawNapiAddon = loadNativeAddon(),
): CoverageDbDiff {
	if (!addon.diffCoverageDbsJson) {
		throw new Error("The native addon does not support coverage databases");
	}
	return JSON.parse(
		addon.diffCoverageDbsJson(JSON.stringify(base), JSON.stringify(head)),
	) as CoverageDbDiff;
}
