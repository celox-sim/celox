/**
 * Lightweight, streaming IEEE 1800-2023 VCD parser for the Celox Playground.
 *
 * Parses VCD text emitted by Celox (`VcdWriter`) or standard simulators into
 * sparse per-signal `VcdSignalTrack`s so memory and parse time scale with
 * O(changes) instead of O(signals * timestamps), bounded by `maxTransitions`:
 * - `$timescale` metadata,
 * - hierarchical `$scope` / `$upscope` names (with single-top prefix stripping
 *   for compact display while keeping the original `rawVcd` verbatim),
 * - 4-state (`0`, `1`, `x`, `z`) scalar and vector values with IEEE 1800-2023
 *   Table 21-10 left-extension rules,
 * - GTKWave/Celox `string` (`s...`) and `real` (`r...`) records,
 * - repeated same-timestamp coalescing and truncation detection
 *   (`$comment VCD dump limit reached $end` or `maxTransitions` cap).
 *
 * @module
 */

import type {
	VcdSignalInfo,
	VcdSignalTrack,
	VcdTrace,
} from "./waveform-viewer.js";

/** Default upper bound on total stored per-signal transitions across a parsed trace. */
export const DEFAULT_MAX_VCD_TRANSITIONS = 500_000;

export interface ParseVcdOptions {
	/** Maximum total per-signal transitions retained across all signals. */
	maxTransitions?: number;
}

const textDecoder = new TextDecoder();

/** Decode GTKWave/Celox C/octal-escaped string payload (`s...` without leading `s`). */
export function unescapeVcdString(raw: string): string {
	const bytes: number[] = [];
	for (let i = 0; i < raw.length; i++) {
		const ch = raw[i];
		if (ch === "\\" && i + 1 < raw.length) {
			const next = raw[i + 1];
			if (next === "\\") {
				bytes.push(0x5c);
				i += 1;
				continue;
			}
			if (next === "n") {
				bytes.push(0x0a);
				i += 1;
				continue;
			}
			if (next === "r") {
				bytes.push(0x0d);
				i += 1;
				continue;
			}
			if (next === "t") {
				bytes.push(0x09);
				i += 1;
				continue;
			}
			if (
				i + 3 < raw.length &&
				next >= "0" &&
				next <= "7" &&
				raw[i + 2] >= "0" &&
				raw[i + 2] <= "7" &&
				raw[i + 3] >= "0" &&
				raw[i + 3] <= "7"
			) {
				bytes.push(Number.parseInt(raw.slice(i + 1, i + 4), 8) & 0xff);
				i += 3;
				continue;
			}
			if (next === "x" && i + 3 < raw.length) {
				const hex = Number.parseInt(raw.slice(i + 2, i + 4), 16);
				if (!Number.isNaN(hex)) {
					bytes.push(hex & 0xff);
					i += 3;
					continue;
				}
			}
		}
		const code = raw.charCodeAt(i);
		if (code < 0x80) {
			bytes.push(code);
		} else {
			for (const b of new TextEncoder().encode(ch)) {
				bytes.push(b);
			}
		}
	}
	return textDecoder.decode(new Uint8Array(bytes));
}

function decodeScalarBit(ch: string): [bigint, bigint] {
	switch (ch) {
		case "0":
			return [0n, 0n];
		case "1":
			return [1n, 0n];
		case "z":
		case "Z":
			return [0n, 1n];
		default:
			// 'x', 'X', or unknown
			return [1n, 1n];
	}
}

/**
 * Decode a VCD binary vector string (without leading `b`/`B`) into `(value, mask)`
 * for a signal of `width` bits following IEEE 1800-2023 Table 21-10 left-extension:
 * leftmost `x`/`X` extends with `x`, leftmost `z`/`Z` extends with `z`, and
 * leftmost `0`/`1` extends with `0`.
 */
export function decodeVcdVector(bits: string, width: number): [bigint, bigint] {
	if (width <= 0) return [0n, 0n];
	const clean = bits.replace(/_/g, "");
	if (clean.length === 0) return [0n, 0n];

	let padded = clean;
	if (padded.length < width) {
		const msb = padded[0].toLowerCase();
		const fill = msb === "x" ? "x" : msb === "z" ? "z" : "0";
		padded = fill.repeat(width - padded.length) + padded;
	} else if (padded.length > width) {
		padded = padded.slice(padded.length - width);
	}

	let value = 0n;
	let mask = 0n;
	for (let i = 0; i < padded.length; i++) {
		value <<= 1n;
		mask <<= 1n;
		const ch = padded[i];
		if (ch === "1") {
			value |= 1n;
		} else if (ch === "z" || ch === "Z") {
			mask |= 1n;
		} else if (ch === "x" || ch === "X") {
			value |= 1n;
			mask |= 1n;
		}
	}
	return [value, mask];
}

function stripCommonTopPrefix(names: string[]): string[] {
	if (names.length === 0) return names;
	const firstDot = names[0].indexOf(".");
	if (firstDot <= 0) return names;
	const prefix = names[0].slice(0, firstDot + 1);
	for (let i = 1; i < names.length; i++) {
		if (!names[i].startsWith(prefix) || names[i].length === prefix.length) {
			return names;
		}
	}
	return names.map((name) => name.slice(prefix.length));
}

function isRangeToken(token: string): boolean {
	return /^\[[^\]]+\]$/.test(token);
}

/**
 * Parse VCD text into a sparse `VcdTrace` ready for `WaveformViewer`.
 */
export function parseVcdText(vcd: string, options?: ParseVcdOptions): VcdTrace {
	const maxTransitions = Math.max(
		1,
		options?.maxTransitions ?? DEFAULT_MAX_VCD_TRANSITIONS,
	);
	const signals: VcdSignalInfo[] = [];
	const rawNames: string[] = [];
	const idToSignals = new Map<string, number[]>();
	const scopeStack: string[] = [];

	let timescale: string | undefined;
	let truncated = false;

	let pos = 0;
	const len = vcd.length;
	const nextToken = (): string | null => {
		while (pos < len && vcd.charCodeAt(pos) <= 32) pos++;
		if (pos >= len) return null;
		const start = pos;
		while (pos < len && vcd.charCodeAt(pos) > 32) pos++;
		return vcd.slice(start, pos);
	};

	const readUntilEnd = (): string[] => {
		const parts: string[] = [];
		for (;;) {
			const t = nextToken();
			if (t === null || t === "$end") break;
			parts.push(t);
		}
		return parts;
	};

	const skipUntilEnd = (): void => {
		for (;;) {
			const t = nextToken();
			if (t === null || t === "$end") break;
		}
	};

	// ── Header section ──
	for (;;) {
		const tok = nextToken();
		if (tok === null) break;
		if (tok === "$enddefinitions") {
			skipUntilEnd();
			break;
		}
		if (tok === "$timescale") {
			const joined = readUntilEnd().join("").trim();
			if (joined.length > 0) timescale = joined;
			continue;
		}
		if (tok === "$scope") {
			const parts = readUntilEnd();
			if (parts.length >= 2) {
				scopeStack.push(parts[1]);
			}
			continue;
		}
		if (tok === "$upscope") {
			skipUntilEnd();
			scopeStack.pop();
			continue;
		}
		if (tok === "$var") {
			const parts = readUntilEnd();
			// `$var <type> <size> <id> <reference> [<range>] $end`
			if (parts.length >= 4) {
				const varType = parts[0].toLowerCase();
				const parsedSize = Number.parseInt(parts[1], 10);
				const id = parts[2];
				const refParts = parts.slice(3);
				if (
					refParts.length > 1 &&
					isRangeToken(refParts[refParts.length - 1])
				) {
					refParts.pop();
				}
				const refName = refParts.join(" ");
				const kind: "bits" | "string" | "real" =
					varType === "string" || parsedSize === 0
						? "string"
						: varType === "real" || varType === "realtime"
							? "real"
							: "bits";
				const width =
					kind === "string"
						? 0
						: kind === "real"
							? 64
							: Number.isFinite(parsedSize) && parsedSize > 0
								? parsedSize
								: 1;
				const fullName =
					scopeStack.length > 0
						? `${scopeStack.join(".")}.${refName}`
						: refName;
				const sigIdx = signals.length;
				signals.push(
					kind === "bits"
						? { name: fullName, width }
						: { name: fullName, width, kind },
				);
				rawNames.push(fullName);
				let list = idToSignals.get(id);
				if (!list) {
					list = [];
					idToSignals.set(id, list);
				}
				list.push(sigIdx);
			}
			continue;
		}
		if (tok === "$comment") {
			if (readUntilEnd().join(" ").includes("VCD dump limit reached")) {
				truncated = true;
			}
			continue;
		}
		if (tok.startsWith("$")) {
			skipUntilEnd();
		}
	}

	const displayNames = stripCommonTopPrefix(rawNames);
	for (let s = 0; s < signals.length; s++) {
		signals[s].name = displayNames[s];
	}

	const tracks: VcdSignalTrack[] = signals.map((sig) =>
		sig.kind === "string" || sig.kind === "real"
			? { timestamps: [], values: [], strings: [] }
			: { timestamps: [], values: [] },
	);

	let currentTime: number | null = null;
	let endTime = 0;
	let totalTransitions = 0;

	const recordBits = (idx: number, val: bigint, mask: bigint): boolean => {
		const track = tracks[idx];
		const t = currentTime ?? 0;
		const n = track.timestamps.length;
		if (n > 0 && track.timestamps[n - 1] === t) {
			track.values[n - 1] = val;
			if (track.masks) {
				track.masks[n - 1] = mask;
			} else if (mask !== 0n) {
				track.masks = new Array<bigint>(n).fill(0n);
				track.masks[n - 1] = mask;
			}
			if (
				n > 1 &&
				track.values[n - 2] === val &&
				(track.masks ? track.masks[n - 2] : 0n) === mask
			) {
				track.timestamps.pop();
				track.values.pop();
				track.masks?.pop();
				totalTransitions--;
			}
			return true;
		}
		if (
			n > 0 &&
			track.values[n - 1] === val &&
			(track.masks ? track.masks[n - 1] : 0n) === mask
		) {
			return true;
		}
		if (totalTransitions >= maxTransitions) {
			truncated = true;
			return false;
		}
		track.timestamps.push(t);
		track.values.push(val);
		if (track.masks) {
			track.masks.push(mask);
		} else if (mask !== 0n) {
			const masks = new Array<bigint>(n + 1).fill(0n);
			masks[n] = mask;
			track.masks = masks;
		}
		totalTransitions++;
		if (t > endTime) endTime = t;
		return true;
	};

	const recordString = (idx: number, str: string): boolean => {
		const track = tracks[idx];
		const strs = track.strings;
		if (!strs) return true;
		const t = currentTime ?? 0;
		const n = track.timestamps.length;
		if (n > 0 && track.timestamps[n - 1] === t) {
			strs[n - 1] = str;
			if (n > 1 && strs[n - 2] === str) {
				track.timestamps.pop();
				track.values.pop();
				strs.pop();
				totalTransitions--;
			}
			return true;
		}
		if (n > 0 && strs[n - 1] === str) {
			return true;
		}
		if (totalTransitions >= maxTransitions) {
			truncated = true;
			return false;
		}
		track.timestamps.push(t);
		track.values.push(0n);
		strs.push(str);
		totalTransitions++;
		if (t > endTime) endTime = t;
		return true;
	};

	// ── Value-change section ──
	let hitLimit = false;
	while (!hitLimit) {
		const tok = nextToken();
		if (tok === null) break;

		if (tok === "$comment") {
			if (readUntilEnd().join(" ").includes("VCD dump limit reached")) {
				truncated = true;
			}
			continue;
		}

		if (
			tok === "$dumpvars" ||
			tok === "$dumpoff" ||
			tok === "$dumpon" ||
			tok === "$dumpall" ||
			tok === "$end"
		) {
			continue;
		}

		if (tok.startsWith("$")) {
			skipUntilEnd();
			continue;
		}

		if (tok.startsWith("#")) {
			const nextTime = Number(tok.slice(1));
			if (!Number.isFinite(nextTime)) continue;
			if (currentTime !== null && currentTime > endTime) {
				endTime = currentTime;
			}
			currentTime = nextTime;
			continue;
		}

		const first = tok[0];

		// Binary vector: `b<bits> <id>`
		if (first === "b" || first === "B") {
			const id = nextToken();
			if (id === null) break;
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const bits = tok.slice(1);
			for (const idx of targets) {
				const [val, mask] = decodeVcdVector(bits, signals[idx].width);
				if (!recordBits(idx, val, mask)) {
					hitLimit = true;
					break;
				}
			}
			continue;
		}

		// Real value: `r<value> <id>`
		if (first === "r" || first === "R") {
			const id = nextToken();
			if (id === null) break;
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const realStr = tok.slice(1);
			for (const idx of targets) {
				if (!recordString(idx, realStr)) {
					hitLimit = true;
					break;
				}
			}
			continue;
		}

		// String value: `s<escaped> <id>` (GTKWave / Celox)
		if (first === "s" || first === "S") {
			const id = nextToken();
			if (id === null) break;
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const decoded = unescapeVcdString(tok.slice(1));
			for (const idx of targets) {
				if (!recordString(idx, decoded)) {
					hitLimit = true;
					break;
				}
			}
			continue;
		}

		// Scalar value: `<0|1|x|X|z|Z><id>`
		if (
			(first === "0" ||
				first === "1" ||
				first === "x" ||
				first === "X" ||
				first === "z" ||
				first === "Z") &&
			tok.length >= 2
		) {
			const id = tok.slice(1);
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const [val, mask] = decodeScalarBit(first);
			for (const idx of targets) {
				if (!recordBits(idx, val, mask)) {
					hitLimit = true;
					break;
				}
			}
		}
	}

	if (!hitLimit && currentTime !== null && currentTime > endTime) {
		endTime = currentTime;
	}

	const trace: VcdTrace = {
		signals,
		snapshots: [],
		tracks,
		endTime,
		transitionCount: totalTransitions,
		rawVcd: vcd,
	};
	if (timescale !== undefined) trace.timescale = timescale;
	if (truncated) trace.truncated = true;
	return trace;
}
