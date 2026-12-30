/**
 * Canvas-based waveform viewer for the Celox Playground.
 *
 * Renders VCD trace data (either dense `snapshots` from `sim.dump(timestamp)`
 * or sparse per-signal `tracks` from `parseVcdText`) with:
 * - Time ruler at top with `$timescale` unit display
 * - Signal name labels on the left (with hierarchical paths)
 * - 1-bit 4-state digital waveforms (`0`/`1` green, `X` red band, `Z` amber mid-line)
 * - Multi-bit 4-state bus waveforms (filled hexagons with hex/dec/oct/bin values)
 * - String and real signal waveforms
 * - Scroll (vertical/horizontal) and zoom (Ctrl+wheel)
 * - Click-to-place cursor with timestamp and per-signal value readout
 *
 * @module
 */

// ── Data types ─────────────────────────────────────────────

export interface VcdSignalInfo {
	name: string;
	width: number;
	kind?: "bits" | "string" | "real";
}

export interface VcdSnapshot {
	timestamp: number;
	values: bigint[];
	/** Optional 4-state unknown masks (`mask=1,val=1` -> X; `mask=1,val=0` -> Z). */
	masks?: bigint[];
	/** Optional decoded string or real values for non-bit signals. */
	strings?: (string | undefined)[];
}

export interface VcdSignalTrack {
	/** Strictly increasing timestamps where this signal changed value. */
	timestamps: number[];
	/** Value at each corresponding timestamp in `timestamps`. */
	values: bigint[];
	/** Optional 4-state unknown masks (allocated only if this signal has X/Z). */
	masks?: bigint[];
	/** Optional decoded string or real text (for `string` / `real` signals). */
	strings?: (string | undefined)[];
}

export interface VcdSample {
	value: bigint;
	mask: bigint;
	string?: string;
}

export interface VcdTrace {
	signals: VcdSignalInfo[];
	/** Dense snapshots (populated by `sim.dump(timestamp)` and legacy callers). */
	snapshots: VcdSnapshot[];
	/**
	 * Sparse per-signal change tracks (populated by `parseVcdText`).
	 * Keeps memory O(changes) instead of O(signals * timestamps).
	 */
	tracks?: VcdSignalTrack[];
	/** Final simulation timestamp when `tracks` is used. */
	endTime?: number;
	/** Total stored per-signal transitions when `tracks` is used. */
	transitionCount?: number;
	/** VCD `$timescale` unit label (e.g. `"1ns"`, `"1ps"`). */
	timescale?: string;
	/** Original VCD text from the simulator, preserved verbatim for download. */
	rawVcd?: string;
	/** Suggested download filename (for example from `$dumpfile`). */
	filename?: string;
	/** Whether VCD output stopped early because a byte or transition limit was reached. */
	truncated?: boolean;
}

// ── Trace query helpers ────────────────────────────────────

/** Binary-search the last index with `timestamps[idx] <= time`, or `-1`. */
export function findLastIndexAtOrBefore(
	timestamps: readonly number[],
	time: number,
): number {
	if (timestamps.length === 0 || timestamps[0] > time) return -1;
	let lo = 0;
	let hi = timestamps.length - 1;
	while (lo < hi) {
		const mid = (lo + hi + 1) >>> 1;
		if (timestamps[mid] <= time) lo = mid;
		else hi = mid - 1;
	}
	return lo;
}

/** Return true if the trace has at least one signal and one recorded sample. */
export function traceHasData(trace: VcdTrace | null): boolean {
	if (!trace || trace.signals.length === 0) return false;
	if (trace.tracks) {
		return trace.tracks.some((tr) => tr.timestamps.length > 0);
	}
	return trace.snapshots.length > 0;
}

/** Return the end timestamp of a trace (dense or sparse). */
export function traceEndTime(trace: VcdTrace): number {
	if (trace.endTime !== undefined) return trace.endTime;
	if (trace.tracks) {
		let maxT = 0;
		for (const tr of trace.tracks) {
			if (tr.timestamps.length > 0) {
				const last = tr.timestamps[tr.timestamps.length - 1];
				if (last > maxT) maxT = last;
			}
		}
		return maxT;
	}
	if (trace.snapshots.length > 0) {
		return trace.snapshots[trace.snapshots.length - 1].timestamp;
	}
	return 0;
}

/** Sample `signalIndex` at `timestamp` from either a sparse or dense `VcdTrace`. */
export function sampleTraceAt(
	trace: VcdTrace,
	signalIndex: number,
	timestamp: number,
): VcdSample | undefined {
	if (signalIndex < 0 || signalIndex >= trace.signals.length) return undefined;
	if (trace.tracks) {
		const track = trace.tracks[signalIndex];
		if (!track) return undefined;
		const k = findLastIndexAtOrBefore(track.timestamps, timestamp);
		if (k < 0) return undefined;
		return {
			value: track.values[k] ?? 0n,
			mask: track.masks?.[k] ?? 0n,
			string: track.strings?.[k],
		};
	}
	const snaps = trace.snapshots;
	if (snaps.length === 0 || snaps[0].timestamp > timestamp) return undefined;
	let lo = 0;
	let hi = snaps.length - 1;
	while (lo < hi) {
		const mid = (lo + hi + 1) >>> 1;
		if (snaps[mid].timestamp <= timestamp) lo = mid;
		else hi = mid - 1;
	}
	const snap = snaps[lo];
	return {
		value: snap.values[signalIndex] ?? 0n,
		mask: snap.masks?.[signalIndex] ?? 0n,
		string: snap.strings?.[signalIndex],
	};
}

// ── VCD text generation ────────────────────────────────────

function vcdId(n: number): string {
	let id = "";
	let num = n;
	do {
		id = String.fromCharCode((num % 94) + 33) + id;
		num = Math.floor(num / 94) - 1;
	} while (num >= 0);
	return id;
}

function escapeVcdString(text: string): string {
	const bytes = new TextEncoder().encode(text);
	let out = "";
	for (const byte of bytes) {
		if (byte === 0x5c) {
			out += "\\\\";
		} else if (byte >= 0x21 && byte <= 0x7e) {
			out += String.fromCharCode(byte);
		} else {
			out += `\\${byte.toString(8).padStart(3, "0")}`;
		}
	}
	return out;
}

function fmtFourStateBits(width: number, val: bigint, mask: bigint): string {
	if (mask === 0n) {
		return width === 1 ? `${val & 1n}` : val.toString(2);
	}
	let bits = "";
	for (let bit = width - 1; bit >= 0; bit--) {
		const shift = BigInt(bit);
		const m = (mask >> shift) & 1n;
		const v = (val >> shift) & 1n;
		if (m === 0n) {
			bits += v === 0n ? "0" : "1";
		} else {
			bits += v === 0n ? "z" : "x";
		}
	}
	return bits;
}

function fmtVal(
	sig: VcdSignalInfo,
	val: bigint,
	mask: bigint,
	str: string | undefined,
	id: string,
): string {
	if (sig.kind === "string") {
		return `s${escapeVcdString(str ?? "")} ${id}`;
	}
	if (sig.kind === "real") {
		return `r${str ?? "0"} ${id}`;
	}
	if (sig.width === 1) {
		return `${fmtFourStateBits(1, val, mask)}${id}`;
	}
	return `b${fmtFourStateBits(sig.width, val, mask)} ${id}`;
}

/** Generate standard VCD text from a trace (for file download). */
export function generateVcdText(trace: VcdTrace): string {
	const L: string[] = [];
	L.push("$date", `  ${new Date().toISOString()}`, "$end");
	L.push("$version celox-playground $end");
	L.push(`$timescale ${trace.timescale ?? "1ps"} $end`);
	L.push("$scope module top $end");
	const ids = trace.signals.map((_, i) => vcdId(i));
	for (let i = 0; i < trace.signals.length; i++) {
		const sig = trace.signals[i];
		const varType =
			sig.kind === "string" ? "string" : sig.kind === "real" ? "real" : "wire";
		L.push(`$var ${varType} ${sig.width} ${ids[i]} ${sig.name} $end`);
	}
	L.push("$upscope $end");
	L.push("$enddefinitions $end");

	if (trace.tracks && trace.snapshots.length === 0) {
		const byTime = new Map<number, Array<[number, number]>>();
		for (let i = 0; i < trace.tracks.length; i++) {
			const tr = trace.tracks[i];
			for (let k = 0; k < tr.timestamps.length; k++) {
				const ts = tr.timestamps[k];
				let list = byTime.get(ts);
				if (!list) {
					list = [];
					byTime.set(ts, list);
				}
				list.push([i, k]);
			}
		}
		const times = [...byTime.keys()].sort((a, b) => a - b);
		L.push("$dumpvars");
		if (times.length > 0) {
			const firstChanges = byTime.get(times[0]) ?? [];
			for (const [sigIdx, k] of firstChanges) {
				const tr = trace.tracks[sigIdx];
				L.push(
					fmtVal(
						trace.signals[sigIdx],
						tr.values[k] ?? 0n,
						tr.masks?.[k] ?? 0n,
						tr.strings?.[k],
						ids[sigIdx],
					),
				);
			}
		}
		L.push("$end");
		for (const ts of times) {
			L.push(`#${ts}`);
			for (const [sigIdx, k] of byTime.get(ts) ?? []) {
				const tr = trace.tracks[sigIdx];
				L.push(
					fmtVal(
						trace.signals[sigIdx],
						tr.values[k] ?? 0n,
						tr.masks?.[k] ?? 0n,
						tr.strings?.[k],
						ids[sigIdx],
					),
				);
			}
		}
		if (
			trace.endTime !== undefined &&
			(times.length === 0 || times[times.length - 1] < trace.endTime)
		) {
			L.push(`#${trace.endTime}`);
		}
		return `${L.join("\n")}\n`;
	}

	L.push("$dumpvars");
	if (trace.snapshots.length > 0) {
		const first = trace.snapshots[0];
		for (let i = 0; i < trace.signals.length; i++) {
			L.push(
				fmtVal(
					trace.signals[i],
					first.values[i] ?? 0n,
					first.masks?.[i] ?? 0n,
					first.strings?.[i],
					ids[i],
				),
			);
		}
	}
	L.push("$end");

	let prevVals: bigint[] | null = null;
	let prevMasks: bigint[] | null = null;
	let prevStrs: (string | undefined)[] | null = null;
	for (const snap of trace.snapshots) {
		L.push(`#${snap.timestamp}`);
		const curMasks = trace.signals.map((_, i) => snap.masks?.[i] ?? 0n);
		const curStrs = trace.signals.map((_, i) => snap.strings?.[i]);
		for (let i = 0; i < trace.signals.length; i++) {
			const val = snap.values[i] ?? 0n;
			const mask = curMasks[i];
			const str = curStrs[i];
			const changed =
				!prevVals ||
				prevVals[i] !== val ||
				(prevMasks && prevMasks[i] !== mask) ||
				(prevStrs && prevStrs[i] !== str);
			if (changed) {
				L.push(fmtVal(trace.signals[i], val, mask, str, ids[i]));
			}
		}
		prevVals = [...snap.values];
		prevMasks = curMasks;
		prevStrs = curStrs;
	}
	return `${L.join("\n")}\n`;
}

// ── Radix formatting ───────────────────────────────────────

export type Radix = "hex" | "dec" | "oct" | "bin";
const RADIX_OPTIONS: { value: Radix; label: string }[] = [
	{ value: "hex", label: "Hex" },
	{ value: "dec", label: "Dec" },
	{ value: "oct", label: "Oct" },
	{ value: "bin", label: "Bin" },
];

function formatTwoStateVal(val: bigint, width: number, radix: Radix): string {
	switch (radix) {
		case "hex":
			return `0x${val.toString(16).toUpperCase()}`;
		case "dec":
			return val.toString(10);
		case "oct":
			return `0o${val.toString(8)}`;
		case "bin":
			return `0b${val.toString(2).padStart(width, "0")}`;
	}
}

function formatGroupedFourState(
	val: bigint,
	mask: bigint,
	width: number,
	groupBits: number,
	prefix: string,
): string {
	const groups = Math.max(1, Math.ceil(width / groupBits));
	let digits = "";
	for (let g = groups - 1; g >= 0; g--) {
		const startBit = g * groupBits;
		const endBit = Math.min(width, startBit + groupBits);
		let hasX = false;
		let hasZ = false;
		let knownVal = 0;
		for (let b = startBit; b < endBit; b++) {
			const shift = BigInt(b);
			const m = (mask >> shift) & 1n;
			const v = (val >> shift) & 1n;
			if (m !== 0n) {
				if (v !== 0n) hasX = true;
				else hasZ = true;
			} else if (v !== 0n) {
				knownVal |= 1 << (b - startBit);
			}
		}
		if (hasX) {
			digits += "X";
		} else if (hasZ) {
			digits += "Z";
		} else {
			digits += knownVal.toString(1 << groupBits).toUpperCase();
		}
	}
	return `${prefix}${digits}`;
}

/** Format a 4-state bit vector in the requested radix. */
export function formatFourStateVal(
	val: bigint,
	mask: bigint,
	width: number,
	radix: Radix,
): string {
	if (width <= 1) {
		if ((mask & 1n) === 0n) return (val & 1n) !== 0n ? "1" : "0";
		return (val & 1n) !== 0n ? "X" : "Z";
	}
	if (mask === 0n) {
		return formatTwoStateVal(val, width, radix);
	}
	if (radix === "bin") {
		return `0b${fmtFourStateBits(width, val, mask)}`;
	}
	if (radix === "oct") {
		return formatGroupedFourState(val, mask, width, 3, "0o");
	}
	if (radix === "hex") {
		return formatGroupedFourState(val, mask, width, 4, "0x");
	}
	// Decimal with X/Z bits: show X/Z when uniform, or 4-state hex when mixed.
	const allBits = (1n << BigInt(width)) - 1n;
	const masked = mask & allBits;
	if (masked === allBits) {
		if ((val & allBits) === allBits) return "X";
		if ((val & allBits) === 0n) return "Z";
	}
	return formatGroupedFourState(val, mask, width, 4, "0x");
}

/** Format a single sample of any signal (bit, string, or real) for display. */
export function formatSampleValue(
	sig: VcdSignalInfo,
	sample: VcdSample,
	radix: Radix,
): string {
	if (sig.kind === "string") {
		return `"${sample.string ?? ""}"`;
	}
	if (sig.kind === "real") {
		return sample.string ?? "0";
	}
	return formatFourStateVal(sample.value, sample.mask, sig.width, radix);
}

/** Format any signal (bit, string, or real) at a dense snapshot for display. */
export function formatSignalValue(
	sig: VcdSignalInfo,
	snap: VcdSnapshot,
	idx: number,
	radix: Radix,
): string {
	return formatSampleValue(
		sig,
		{
			value: snap.values[idx] ?? 0n,
			mask: snap.masks?.[idx] ?? 0n,
			string: snap.strings?.[idx],
		},
		radix,
	);
}

function defaultRadix(width: number): Radix {
	return width <= 8 ? "dec" : "hex";
}

// ── Theme constants ────────────────────────────────────────

const BG = "#0d1117";
const NAMES_BG = "#161b22";
const TRACE_1BIT = "#3fb950";
const TRACE_BUS = "#58a6ff";
const BUS_FILL = "#0d2847";
const TRACE_X = "#f85149";
const FILL_X = "rgba(248, 81, 73, 0.22)";
const TRACE_Z = "#d29922";
const FILL_Z = "rgba(210, 153, 34, 0.18)";
const TRACE_STR = "#a371f7";
const FILL_STR = "#261640";
const RULER_COLOR = "#8b949e";
const GRID_COLOR = "#21262d";
const TEXT_COLOR = "#c9d1d9";
const TEXT_DIM = "#8b949e";
const CURSOR_COLOR = "#e94560";
const ROW_ALT_BG = "#0f1419";

const ROW_HEIGHT = 30;
const MIN_NAME_WIDTH = 150;
const MAX_NAME_WIDTH = 230;
const RULER_HEIGHT = 26;
const SIGNAL_PAD = 5;
const TRANSITION_W = 3;

type BitState = "0" | "1" | "x" | "z";

function bitStateFrom(val: bigint, mask: bigint): BitState {
	if ((mask & 1n) === 0n) return (val & 1n) !== 0n ? "1" : "0";
	return (val & 1n) !== 0n ? "x" : "z";
}

function getBitState(snap: VcdSnapshot, idx: number): BitState {
	return bitStateFrom(snap.values[idx] ?? 0n, snap.masks?.[idx] ?? 0n);
}

function sameBusValue(
	sig: VcdSignalInfo,
	a: VcdSnapshot,
	b: VcdSnapshot,
	idx: number,
): boolean {
	if (sig.kind === "string" || sig.kind === "real") {
		return (a.strings?.[idx] ?? "") === (b.strings?.[idx] ?? "");
	}
	return (
		(a.values[idx] ?? 0n) === (b.values[idx] ?? 0n) &&
		(a.masks?.[idx] ?? 0n) === (b.masks?.[idx] ?? 0n)
	);
}

// ── Waveform Viewer ────────────────────────────────────────

export class WaveformViewer {
	private canvas: HTMLCanvasElement;
	private ctx: CanvasRenderingContext2D;
	private trace: VcdTrace | null = null;
	private nameWidth = MIN_NAME_WIDTH;
	private scrollX = 0;
	private scrollY = 0;
	private pxPerUnit = 4;
	private cursorTime: number | null = null;
	private container: HTMLElement;
	private resizeObs: ResizeObserver;
	private radixMap = new Map<string, Radix>(); // signal name → radix
	private ctxMenu: HTMLElement | null = null;

	constructor(container: HTMLElement) {
		this.container = container;
		this.canvas = document.createElement("canvas");
		this.canvas.style.cssText = "display:block;width:100%;height:100%;";
		container.appendChild(this.canvas);
		this.ctx = this.canvas.getContext("2d")!;

		this.canvas.addEventListener("wheel", this.onWheel.bind(this), {
			passive: false,
		});
		this.canvas.addEventListener("click", this.onClick.bind(this));
		this.canvas.addEventListener("contextmenu", this.onContextMenu.bind(this));

		this.resizeObs = new ResizeObserver(() => this.render());
		this.resizeObs.observe(container);
	}

	setTrace(trace: VcdTrace): void {
		this.trace = trace;
		const maxNameLen = trace.signals.reduce(
			(max, sig) => Math.max(max, sig.name.length),
			0,
		);
		this.nameWidth = Math.max(
			MIN_NAME_WIDTH,
			Math.min(MAX_NAME_WIDTH, Math.round(maxNameLen * 7.2 + 48)),
		);
		// Auto-fit horizontally
		const maxT = traceEndTime(trace);
		const avail = this.container.clientWidth - this.nameWidth - 60;
		if (maxT > 0 && avail > 0) {
			this.pxPerUnit = Math.max(0.5, Math.min(40, avail / maxT));
		} else {
			this.pxPerUnit = 4;
		}
		this.scrollX = 0;
		this.scrollY = 0;
		this.cursorTime = null;
		this.render();
	}

	hasTrace(): boolean {
		return traceHasData(this.trace);
	}

	fit(): void {
		if (!this.trace || !traceHasData(this.trace)) return;
		const maxT = traceEndTime(this.trace);
		const avail = this.container.clientWidth - this.nameWidth - 60;
		if (maxT > 0 && avail > 0) {
			this.pxPerUnit = Math.max(0.5, Math.min(40, avail / maxT));
		}
		this.scrollX = 0;
		this.render();
	}

	zoomIn(): void {
		this.pxPerUnit = Math.min(100, this.pxPerUnit * 1.4);
		this.render();
	}

	zoomOut(): void {
		this.pxPerUnit = Math.max(0.1, this.pxPerUnit / 1.4);
		this.render();
	}

	render(): void {
		const dpr = window.devicePixelRatio || 1;
		const w = this.container.clientWidth;
		const h = this.container.clientHeight;
		if (w === 0 || h === 0) return;
		this.canvas.width = w * dpr;
		this.canvas.height = h * dpr;
		this.canvas.style.width = `${w}px`;
		this.canvas.style.height = `${h}px`;
		const ctx = this.ctx;
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

		if (!this.trace || !traceHasData(this.trace)) {
			ctx.fillStyle = BG;
			ctx.fillRect(0, 0, w, h);
			ctx.fillStyle = TEXT_DIM;
			ctx.font = "13px system-ui, sans-serif";
			ctx.textAlign = "center";
			ctx.fillText(
				"No waveform data. Run a timed SV testbench or call sim.dump(timestamp).",
				w / 2,
				h / 2,
			);
			return;
		}

		const { signals } = this.trace;
		const nameW = this.nameWidth;
		const maxT = traceEndTime(this.trace);
		const timeToX = (t: number) => nameW + t * this.pxPerUnit - this.scrollX;

		// --- Background ---
		ctx.fillStyle = BG;
		ctx.fillRect(0, 0, w, h);

		// --- Alternating row backgrounds ---
		for (let i = 0; i < signals.length; i++) {
			const y = RULER_HEIGHT + i * ROW_HEIGHT - this.scrollY;
			if (y + ROW_HEIGHT < RULER_HEIGHT || y > h) continue;
			if (i % 2 === 1) {
				ctx.fillStyle = ROW_ALT_BG;
				ctx.fillRect(nameW, Math.max(RULER_HEIGHT, y), w - nameW, ROW_HEIGHT);
			}
		}

		// --- Vertical grid lines ---
		const tickIv = this.tickInterval();
		const startTick =
			Math.floor(this.scrollX / this.pxPerUnit / tickIv) * tickIv;
		ctx.strokeStyle = GRID_COLOR;
		ctx.lineWidth = 1;
		for (let t = startTick; t <= maxT + tickIv; t += tickIv) {
			const x = timeToX(t);
			if (x < nameW || x > w) continue;
			ctx.beginPath();
			ctx.moveTo(x, RULER_HEIGHT);
			ctx.lineTo(x, h);
			ctx.stroke();
		}

		// --- Waveform traces (clipped to waveform area) ---
		ctx.save();
		ctx.beginPath();
		ctx.rect(nameW, RULER_HEIGHT, w - nameW, h - RULER_HEIGHT);
		ctx.clip();

		for (let i = 0; i < signals.length; i++) {
			const y = RULER_HEIGHT + i * ROW_HEIGHT - this.scrollY;
			if (y + ROW_HEIGHT < RULER_HEIGHT || y > h) continue;
			this.drawTrace(ctx, i, y, w, timeToX);
		}
		ctx.restore();

		// --- Cursor ---
		if (this.cursorTime !== null) {
			const cx = timeToX(this.cursorTime);
			if (cx >= nameW && cx <= w) {
				ctx.strokeStyle = CURSOR_COLOR;
				ctx.lineWidth = 1;
				ctx.setLineDash([4, 3]);
				ctx.beginPath();
				ctx.moveTo(cx, RULER_HEIGHT);
				ctx.lineTo(cx, h);
				ctx.stroke();
				ctx.setLineDash([]);
			}
		}

		// --- Row separators ---
		ctx.strokeStyle = GRID_COLOR;
		ctx.lineWidth = 1;
		for (let i = 0; i <= signals.length; i++) {
			const y = RULER_HEIGHT + i * ROW_HEIGHT - this.scrollY;
			if (y < RULER_HEIGHT || y > h) continue;
			ctx.beginPath();
			ctx.moveTo(0, y);
			ctx.lineTo(w, y);
			ctx.stroke();
		}

		// --- Names column background (drawn over waveform for clean edge) ---
		ctx.fillStyle = NAMES_BG;
		ctx.fillRect(0, RULER_HEIGHT, nameW, h - RULER_HEIGHT);
		ctx.strokeStyle = GRID_COLOR;
		ctx.lineWidth = 1;
		ctx.beginPath();
		ctx.moveTo(nameW, 0);
		ctx.lineTo(nameW, h);
		ctx.stroke();

		// --- Signal names (clipped to name column) ---
		ctx.save();
		ctx.beginPath();
		ctx.rect(0, RULER_HEIGHT, nameW - 1, h - RULER_HEIGHT);
		ctx.clip();

		const hasCursor = this.cursorTime !== null;
		const maxNameDrawW = hasCursor ? Math.max(50, nameW - 62) : nameW - 16;

		for (let i = 0; i < signals.length; i++) {
			const y = RULER_HEIGHT + i * ROW_HEIGHT - this.scrollY;
			if (y + ROW_HEIGHT < RULER_HEIGHT || y > h) continue;

			// Row separator in name column
			ctx.strokeStyle = GRID_COLOR;
			ctx.beginPath();
			ctx.moveTo(0, y + ROW_HEIGHT);
			ctx.lineTo(nameW, y + ROW_HEIGHT);
			ctx.stroke();

			const sig = signals[i];
			const hasSub =
				sig.kind === "string" || sig.kind === "real" || sig.width > 1;
			ctx.fillStyle = TEXT_COLOR;
			ctx.font = '11px "Fira Code", monospace';
			ctx.textAlign = "right";
			const labelY = hasSub ? y + ROW_HEIGHT / 2 : y + ROW_HEIGHT / 2 + 4;
			ctx.fillText(sig.name, nameW - 10, labelY, maxNameDrawW);

			if (hasSub) {
				ctx.fillStyle = TEXT_DIM;
				ctx.font = "9px system-ui, sans-serif";
				ctx.textAlign = "right";
				const sub =
					sig.kind === "string"
						? "string"
						: sig.kind === "real"
							? "real"
							: `[${sig.width - 1}:0] ${this.getRadix(sig.name, sig.width)}`;
				ctx.fillText(sub, nameW - 10, labelY + 11, maxNameDrawW);
			}

			// Cursor value column (overlay on left of names column)
			if (this.cursorTime !== null) {
				const sample = sampleTraceAt(this.trace, i, this.cursorTime);
				if (sample) {
					const radix = this.getRadix(sig.name, sig.width);
					const txt = formatSampleValue(sig, sample, radix);
					ctx.fillStyle = CURSOR_COLOR;
					ctx.font = "9px monospace";
					ctx.textAlign = "left";
					ctx.fillText(txt, 6, y + ROW_HEIGHT / 2 + 4, 52);
				}
			}
		}
		ctx.restore();

		// --- Ruler bar (on top of everything) ---
		ctx.fillStyle = NAMES_BG;
		ctx.fillRect(0, 0, w, RULER_HEIGHT);
		ctx.strokeStyle = GRID_COLOR;
		ctx.lineWidth = 1;
		ctx.beginPath();
		ctx.moveTo(0, RULER_HEIGHT);
		ctx.lineTo(w, RULER_HEIGHT);
		ctx.stroke();

		ctx.fillStyle = RULER_COLOR;
		ctx.font = "10px system-ui, sans-serif";
		ctx.textAlign = "center";
		for (let t = startTick; t <= maxT + tickIv; t += tickIv) {
			const x = timeToX(t);
			if (x < nameW - 20 || x > w + 20) continue;
			ctx.strokeStyle = RULER_COLOR;
			ctx.beginPath();
			ctx.moveTo(x, RULER_HEIGHT - 5);
			ctx.lineTo(x, RULER_HEIGHT);
			ctx.stroke();
			ctx.fillText(`${t}`, x, RULER_HEIGHT - 8);
		}

		// Cursor time label in ruler
		if (this.cursorTime !== null) {
			const cx = timeToX(this.cursorTime);
			if (cx >= nameW && cx <= w) {
				ctx.fillStyle = CURSOR_COLOR;
				ctx.font = "bold 10px system-ui, sans-serif";
				ctx.textAlign = "center";
				ctx.fillText(`t=${this.cursorTime}`, cx, 12);
			}
		}

		// Ruler left corner label
		ctx.fillStyle = this.trace.truncated ? TRACE_Z : TEXT_DIM;
		ctx.font = "10px system-ui, sans-serif";
		ctx.textAlign = "center";
		const unitLabel = this.trace.timescale ?? "ns";
		ctx.fillText(
			this.trace.truncated ? `${unitLabel} (truncated)` : unitLabel,
			nameW / 2,
			RULER_HEIGHT - 8,
			nameW - 8,
		);
	}

	clear(): void {
		this.trace = null;
		this.render();
	}

	destroy(): void {
		this.dismissCtxMenu();
		this.resizeObs.disconnect();
		this.canvas.remove();
	}

	// ── Drawing helpers ───────────────────────────────

	private drawTrace(
		ctx: CanvasRenderingContext2D,
		idx: number,
		y: number,
		canvasW: number,
		timeToX: (t: number) => number,
	): void {
		const trace = this.trace!;
		const sig = trace.signals[idx];
		const top = y + SIGNAL_PAD;
		const bot = y + ROW_HEIGHT - SIGNAL_PAD;
		const mid = (top + bot) / 2;

		const isScalar =
			sig.width === 1 && sig.kind !== "string" && sig.kind !== "real";
		if (trace.tracks) {
			const track = trace.tracks[idx];
			if (!track || track.timestamps.length === 0) return;
			if (isScalar) {
				this.draw1bitTrack(ctx, track, top, bot, mid, canvasW, timeToX);
			} else {
				this.drawBusTrack(ctx, sig, track, top, bot, mid, canvasW, timeToX);
			}
			return;
		}

		if (trace.snapshots.length === 0) return;
		if (isScalar) {
			this.draw1bit(ctx, idx, top, bot, mid, canvasW, timeToX);
		} else {
			this.drawBus(ctx, idx, top, bot, mid, canvasW, timeToX);
		}
	}

	private draw1bitSegment(
		ctx: CanvasRenderingContext2D,
		state: BitState,
		prevState: BitState | null,
		x1: number,
		x2: number,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
	): void {
		const nameW = this.nameWidth;
		if (x2 < nameW || x1 > canvasW) return;
		const cx1 = Math.max(nameW, x1);
		const cx2 = Math.min(canvasW + 10, x2);
		const stateY = (s: BitState) => (s === "1" ? top : s === "0" ? bot : mid);

		if (state === "x") {
			ctx.fillStyle = FILL_X;
			ctx.fillRect(cx1, top, Math.max(1, cx2 - cx1), bot - top);
			ctx.strokeStyle = TRACE_X;
			ctx.lineWidth = 1.5;
			ctx.beginPath();
			ctx.moveTo(cx1, top);
			ctx.lineTo(cx2, top);
			ctx.moveTo(cx1, bot);
			ctx.lineTo(cx2, bot);
			if (x1 >= nameW && prevState !== null) {
				ctx.moveTo(x1, top);
				ctx.lineTo(x1, bot);
			}
			ctx.stroke();
		} else {
			const yVal = stateY(state);
			ctx.strokeStyle = state === "z" ? TRACE_Z : TRACE_1BIT;
			ctx.lineWidth = 1.5;
			ctx.beginPath();
			if (x1 >= nameW && prevState !== null) {
				if (prevState === "x") {
					ctx.moveTo(x1, top);
					ctx.lineTo(x1, bot);
				} else {
					const prevY = stateY(prevState);
					if (prevY !== yVal) {
						ctx.moveTo(x1, prevY);
						ctx.lineTo(x1, yVal);
					}
				}
			}
			ctx.moveTo(cx1, yVal);
			ctx.lineTo(cx2, yVal);
			ctx.stroke();
		}
	}

	private drawBusSegment(
		ctx: CanvasRenderingContext2D,
		sig: VcdSignalInfo,
		sample: VcdSample,
		x1: number,
		x2: number,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
	): void {
		const nameW = this.nameWidth;
		if (x2 < nameW || x1 > canvasW) return;
		const cx1 = Math.max(nameW, x1);
		const cx2 = Math.min(canvasW + 10, x2);
		const txStart = cx1 + (x1 >= nameW ? TRANSITION_W : 0);

		let fillColor = BUS_FILL;
		let strokeColor = TRACE_BUS;
		if (sig.kind === "string" || sig.kind === "real") {
			fillColor = FILL_STR;
			strokeColor = TRACE_STR;
		} else if (sample.mask !== 0n) {
			if ((sample.mask & sample.value) !== 0n) {
				fillColor = FILL_X;
				strokeColor = TRACE_X;
			} else {
				fillColor = FILL_Z;
				strokeColor = TRACE_Z;
			}
		}

		// Fill
		ctx.fillStyle = fillColor;
		ctx.beginPath();
		ctx.moveTo(txStart, top);
		ctx.lineTo(cx2, top);
		ctx.lineTo(cx2, bot);
		ctx.lineTo(txStart, bot);
		ctx.closePath();
		ctx.fill();

		// Top/bottom lines
		ctx.strokeStyle = strokeColor;
		ctx.lineWidth = 1;
		ctx.beginPath();
		ctx.moveTo(txStart, top);
		ctx.lineTo(cx2, top);
		ctx.stroke();
		ctx.beginPath();
		ctx.moveTo(txStart, bot);
		ctx.lineTo(cx2, bot);
		ctx.stroke();

		// Transition diamond at start
		if (x1 >= nameW) {
			ctx.beginPath();
			ctx.moveTo(x1, mid);
			ctx.lineTo(x1 + TRANSITION_W, top);
			ctx.stroke();
			ctx.beginPath();
			ctx.moveTo(x1, mid);
			ctx.lineTo(x1 + TRANSITION_W, bot);
			ctx.stroke();
		}

		// Value text
		const textW = cx2 - txStart - 4;
		if (textW > 18) {
			const radix = this.getRadix(sig.name, sig.width);
			const valStr = formatSampleValue(sig, sample, radix);
			ctx.fillStyle = TEXT_COLOR;
			ctx.font = '10px "Fira Code", monospace';
			ctx.textAlign = "center";
			ctx.fillText(valStr, (txStart + cx2) / 2, mid + 3, textW);
		}
	}

	private draw1bitTrack(
		ctx: CanvasRenderingContext2D,
		track: VcdSignalTrack,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
		timeToX: (t: number) => number,
	): void {
		const visStartTime = this.scrollX / this.pxPerUnit;
		const visEndTime =
			(this.scrollX + canvasW - this.nameWidth) / this.pxPerUnit;
		const startIdx = Math.max(
			0,
			findLastIndexAtOrBefore(track.timestamps, visStartTime),
		);
		const n = track.timestamps.length;
		let prevState: BitState | null =
			startIdx > 0
				? bitStateFrom(
						track.values[startIdx - 1] ?? 0n,
						track.masks?.[startIdx - 1] ?? 0n,
					)
				: null;

		for (let k = startIdx; k < n; k++) {
			const ts = track.timestamps[k];
			if (ts > visEndTime) break;
			const state = bitStateFrom(track.values[k] ?? 0n, track.masks?.[k] ?? 0n);
			const x1 = timeToX(ts);
			const x2 =
				k + 1 < n
					? timeToX(track.timestamps[k + 1])
					: Math.max(x1 + 30, canvasW);
			this.draw1bitSegment(
				ctx,
				state,
				prevState,
				x1,
				x2,
				top,
				bot,
				mid,
				canvasW,
			);
			prevState = state;
		}
	}

	private drawBusTrack(
		ctx: CanvasRenderingContext2D,
		sig: VcdSignalInfo,
		track: VcdSignalTrack,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
		timeToX: (t: number) => number,
	): void {
		const visStartTime = this.scrollX / this.pxPerUnit;
		const visEndTime =
			(this.scrollX + canvasW - this.nameWidth) / this.pxPerUnit;
		const startIdx = Math.max(
			0,
			findLastIndexAtOrBefore(track.timestamps, visStartTime),
		);
		const n = track.timestamps.length;

		for (let k = startIdx; k < n; k++) {
			const ts = track.timestamps[k];
			if (ts > visEndTime) break;
			const x1 = timeToX(ts);
			const x2 =
				k + 1 < n
					? timeToX(track.timestamps[k + 1])
					: Math.max(x1 + 50, canvasW);
			this.drawBusSegment(
				ctx,
				sig,
				{
					value: track.values[k] ?? 0n,
					mask: track.masks?.[k] ?? 0n,
					string: track.strings?.[k],
				},
				x1,
				x2,
				top,
				bot,
				mid,
				canvasW,
			);
		}
	}

	private draw1bit(
		ctx: CanvasRenderingContext2D,
		idx: number,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
		timeToX: (t: number) => number,
	): void {
		const { snapshots } = this.trace!;
		let prevState: BitState | null = null;
		let t = 0;
		while (t < snapshots.length) {
			const state = getBitState(snapshots[t], idx);
			let nextT = t + 1;
			while (
				nextT < snapshots.length &&
				getBitState(snapshots[nextT], idx) === state
			) {
				nextT++;
			}

			const x1 = timeToX(snapshots[t].timestamp);
			const x2 =
				nextT < snapshots.length
					? timeToX(snapshots[nextT].timestamp)
					: Math.max(x1 + 30, canvasW);
			this.draw1bitSegment(
				ctx,
				state,
				prevState,
				x1,
				x2,
				top,
				bot,
				mid,
				canvasW,
			);
			prevState = state;
			t = nextT;
		}
	}

	private drawBus(
		ctx: CanvasRenderingContext2D,
		idx: number,
		top: number,
		bot: number,
		mid: number,
		canvasW: number,
		timeToX: (t: number) => number,
	): void {
		const { signals, snapshots } = this.trace!;
		const sig = signals[idx];

		let t = 0;
		while (t < snapshots.length) {
			const snap = snapshots[t];
			let nextT = t + 1;
			while (
				nextT < snapshots.length &&
				sameBusValue(sig, snap, snapshots[nextT], idx)
			) {
				nextT++;
			}

			const x1 = timeToX(snap.timestamp);
			const x2 =
				nextT < snapshots.length
					? timeToX(snapshots[nextT].timestamp)
					: Math.max(x1 + 50, canvasW);
			this.drawBusSegment(
				ctx,
				sig,
				{
					value: snap.values[idx] ?? 0n,
					mask: snap.masks?.[idx] ?? 0n,
					string: snap.strings?.[idx],
				},
				x1,
				x2,
				top,
				bot,
				mid,
				canvasW,
			);
			t = nextT;
		}
	}

	// ── Tick interval ────────────────────────────────

	private tickInterval(): number {
		const minPx = 60;
		const raw = minPx / this.pxPerUnit;
		const mag = 10 ** Math.floor(Math.log10(raw));
		const norm = raw / mag;
		const nice = norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 5 ? 5 : 10;
		return Math.max(1, nice * mag);
	}

	// ── Event handlers ───────────────────────────────

	private onWheel(e: WheelEvent): void {
		e.preventDefault();
		const nameW = this.nameWidth;
		if (e.ctrlKey || e.metaKey) {
			const rect = this.canvas.getBoundingClientRect();
			const mouseX = e.clientX - rect.left;
			const tAtMouse = (mouseX - nameW + this.scrollX) / this.pxPerUnit;
			const factor = e.deltaY > 0 ? 0.8 : 1.25;
			this.pxPerUnit = Math.max(0.1, Math.min(100, this.pxPerUnit * factor));
			this.scrollX = tAtMouse * this.pxPerUnit - (mouseX - nameW);
			this.scrollX = Math.max(0, this.scrollX);
		} else if (e.shiftKey) {
			this.scrollX = Math.max(0, this.scrollX + e.deltaY);
		} else {
			if (this.trace) {
				const maxY = Math.max(
					0,
					this.trace.signals.length * ROW_HEIGHT -
						(this.container.clientHeight - RULER_HEIGHT),
				);
				this.scrollY = Math.max(0, Math.min(maxY, this.scrollY + e.deltaY));
			}
		}
		this.render();
	}

	private onClick(e: MouseEvent): void {
		this.dismissCtxMenu();
		const rect = this.canvas.getBoundingClientRect();
		const x = e.clientX - rect.left;
		if (x > this.nameWidth) {
			this.cursorTime = Math.max(
				0,
				Math.round((x - this.nameWidth + this.scrollX) / this.pxPerUnit),
			);
			this.render();
		}
	}

	// ── Per-signal radix ─────────────────────────────

	private getRadix(name: string, width: number): Radix {
		return this.radixMap.get(name) ?? defaultRadix(width);
	}

	private signalAtY(clientY: number): number {
		const rect = this.canvas.getBoundingClientRect();
		const y = clientY - rect.top;
		const idx = Math.floor((y - RULER_HEIGHT + this.scrollY) / ROW_HEIGHT);
		if (!this.trace || idx < 0 || idx >= this.trace.signals.length) return -1;
		return idx;
	}

	private onContextMenu(e: MouseEvent): void {
		const rect = this.canvas.getBoundingClientRect();
		const x = e.clientX - rect.left;
		// Only show context menu in the signal name column
		if (x > this.nameWidth) return;

		const idx = this.signalAtY(e.clientY);
		if (idx < 0 || !this.trace) return;
		const sig = this.trace.signals[idx];
		if (sig.kind === "string" || sig.kind === "real" || sig.width <= 1) return;

		e.preventDefault();
		this.dismissCtxMenu();

		const menu = document.createElement("div");
		menu.style.cssText = `
			position: fixed; left: ${e.clientX}px; top: ${e.clientY}px;
			background: #1c2333; border: 1px solid #0f3460; border-radius: 4px;
			padding: 4px 0; z-index: 9999; font-size: 12px; font-family: system-ui, sans-serif;
			box-shadow: 0 4px 12px rgba(0,0,0,0.5); min-width: 100px;
		`;

		const current = this.getRadix(sig.name, sig.width);
		for (const opt of RADIX_OPTIONS) {
			const item = document.createElement("div");
			item.textContent = opt.label;
			item.style.cssText = `
				padding: 4px 16px; cursor: pointer; color: ${opt.value === current ? "#e94560" : "#c9d1d9"};
				font-weight: ${opt.value === current ? "600" : "400"};
			`;
			item.addEventListener("mouseenter", () => {
				item.style.background = "#0f3460";
			});
			item.addEventListener("mouseleave", () => {
				item.style.background = "transparent";
			});
			item.addEventListener("click", () => {
				this.radixMap.set(sig.name, opt.value);
				this.dismissCtxMenu();
				this.render();
			});
			menu.appendChild(item);
		}

		document.body.appendChild(menu);
		this.ctxMenu = menu;

		// Dismiss on next click anywhere
		const dismiss = () => {
			this.dismissCtxMenu();
			document.removeEventListener("click", dismiss);
		};
		setTimeout(() => document.addEventListener("click", dismiss), 0);
	}

	private dismissCtxMenu(): void {
		if (this.ctxMenu) {
			this.ctxMenu.remove();
			this.ctxMenu = null;
		}
	}
}
