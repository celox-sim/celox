/**
 * @celox-sim/celox
 *
 * TypeScript runtime for Celox HDL simulation.
 * Provides zero-FFI signal I/O via SharedArrayBuffer + DataView,
 * with NAPI calls only for control operations (tick, runUntil, etc.).
 *
 * @packageDocumentation
 */

// Checkpoints
export { SimulationCheckpoint, SimulatorCheckpoint } from "./checkpoint.js";
/** @internal */
export type { DirtyState } from "./dut.js";
/** @internal */
export { createChildDut, createDut, readFourState } from "./dut.js";
/** @internal */
export type {
	HierarchyNode,
	RawNapiAddon,
	RawNapiSimulationHandle,
	RawNapiSimulatorHandle,
} from "./napi-helpers.js";
/** @internal */
export {
	buildNapiOpts,
	buildPortsFromLayout,
	clearJitCache,
	coverageDatabaseToReport,
	createSimulationBridge,
	createSimulatorBridge,
	diffCoverageDatabases,
	loadNativeAddon,
	mergeCoverageDatabases,
	parseHierarchyLayout,
	parseNapiLayout,
	parseSignalPath,
	wrapDirectSimulationHandle,
	wrapDirectSimulatorHandle,
} from "./napi-helpers.js";
// Simulation (time-based)
export { Simulation } from "./simulation.js";
// Simulator (event-based)
export { Simulator } from "./simulator.js";
export type {
	InjectedTbComponent,
	RunTestOptions,
	TbComponentContext,
	TbComponentDefinition,
	TbComponentEffects,
	TbFourStateValue,
	TbMethodArgument,
	TbMethodDefinition,
	TbMethodResult,
	TbOutputValue,
	TbParameter,
	TbPort,
} from "./testbench.js";
export {
	defineTbComponent,
	runTest,
	runTestFromProject,
	runTestWithFrontendArtifact,
} from "./testbench.js";
// Runtime events
// Core types
/** @internal */
export type {
	AssertionSite,
	BinReport,
	ClockEdge,
	CoverageDatabase,
	CoverageDbBin,
	CoverageDbCrossDim,
	CoverageDbCrossShape,
	CoverageDbDiff,
	CoverageDbGroup,
	CoverageDbGroupDiff,
	CoverageDbInstance,
	CoverageDbItem,
	CoverageDbItemDiff,
	CoverageDbRun,
	CoverageReport,
	CovergroupInstanceReport,
	CovergroupReport,
	CoverItemReport,
	CreateResult,
	EventHandle,
	FourStateSignalValue,
	FourStateValue,
	FrontendSimulatorHandle,
	LoopBreak,
	ModuleDefinition,
	NativeCheckpoint,
	NativeFrontendSimulatorHandle,
	NativeHandle,
	NativeSimulationCheckpoint,
	NativeSimulationHandle,
	NativeSimulatorHandle,
	ParamOverride,
	PortInfo,
	Report,
	RuntimeEvent,
	Severity,
	SignalLayout,
	SimulatorOptions,
	SourceFile,
	TrueLoopSpec,
	WasmFrontendSimulatorHandle,
} from "./types.js";
// 4-state helpers
// Error types
export {
	FourState,
	isFourStateValue,
	SimulationTimeoutError,
	X,
	Z,
} from "./types.js";

// WASM bridge for browser simulation
/** @internal */
export type {
	RawWasmSimulatorHandle,
	WasmBridgeResult,
} from "./wasm-bridge.js";
export {
	createWasmSimulatorBridge,
	createWasmSimulatorBridgeAsync,
	isWasmHandle,
} from "./wasm-bridge.js";

// NAPI bridge (backward compat — re-exports from napi-helpers)
// Consumers that import from "./napi-bridge.js" still work.
