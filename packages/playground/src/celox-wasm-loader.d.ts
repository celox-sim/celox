import type {
	CeloxSourceFile,
	TimedTestbenchOptions,
} from "./celox-compiler-protocol.js";

export function genTsFromSource(sources: CeloxSourceFile[]): string;

export function runTimedTestbench(
	sources: CeloxSourceFile[],
	top: string,
	options?: TimedTestbenchOptions,
): string;

export class NativeSimulatorHandle {
	constructor(
		sources: CeloxSourceFile[],
		top: string,
		options?: { fourState?: boolean },
	);
	readonly layoutJson: string;
	readonly eventsJson: string;
	readonly fourStateInitRegionsJson: string;
	readonly totalSize: number;
	initialMemoryBytes(): Uint8Array;
	combWasmBytes(): Uint8Array;
	eventWasmBytes(name: string): Uint8Array;
	edgePlansJson(): string;
	eventPhaseWasmBytes(name: string, phase: "evalOnly" | "apply"): Uint8Array;
	dispose(): void;
}

export class WasmRuntimeHeap {
	encodeString(text: string): number;
	decodeString(handle: number): string;
	heapCall(code: bigint, a: bigint, b: bigint, c: bigint): bigint;
	dispose(): void;
}
