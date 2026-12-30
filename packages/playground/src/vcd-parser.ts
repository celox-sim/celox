/**
 * Lightweight IEEE 1800-2023 VCD parser for the Celox Playground.
 *
 * Parses VCD text emitted by Celox (`VcdWriter`) or standard simulators into
 * the `VcdTrace` representation consumed by `WaveformViewer`, preserving:
 * - `$timescale` metadata,
 * - hierarchical `$scope` / `$upscope` names (with single-top prefix stripping
 *   for compact display while keeping the original `rawVcd` verbatim),
 * - 4-state (`0`, `1`, `x`, `z`) scalar and vector values with IEEE 1800-2023
 *   Table 21-10 left-extension rules,
 * - GTKWave/Celox `string` (`s...`) and `real` (`r...`) records,
 * - repeated same-timestamp coalescing and truncation detection
 *   (`$comment VCD dump limit reached $end`).
 *
 * @module
 */

import type {
	VcdSignalInfo,
	VcdSnapshot,
	VcdTrace,
} from "./waveform-viewer.js";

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
		// Plain printable ASCII (or literal UTF-8 char if present)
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
 * Parse VCD text into a `VcdTrace` ready for `WaveformViewer`.
 */
export function parseVcdText(vcd: string): VcdTrace {
	const tokens = vcd.trim().split(/\s+/).filter(Boolean);
	const signals: VcdSignalInfo[] = [];
	const rawNames: string[] = [];
	const idToSignals = new Map<string, number[]>();
	const scopeStack: string[] = [];

	let timescale: string | undefined;
	let truncated = false;
	let i = 0;

	// ── Header section ──
	while (i < tokens.length) {
		const tok = tokens[i++];
		if (tok === "$enddefinitions") {
			while (i < tokens.length && tokens[i] !== "$end") i++;
			if (i < tokens.length) i++;
			break;
		}
		if (tok === "$timescale") {
			const parts: string[] = [];
			while (i < tokens.length && tokens[i] !== "$end") {
				parts.push(tokens[i++]);
			}
			if (i < tokens.length) i++;
			const joined = parts.join("").trim();
			if (joined.length > 0) timescale = joined;
			continue;
		}
		if (tok === "$scope") {
			const parts: string[] = [];
			while (i < tokens.length && tokens[i] !== "$end") {
				parts.push(tokens[i++]);
			}
			if (i < tokens.length) i++;
			// `$scope <type> <identifier> $end`
			if (parts.length >= 2) {
				scopeStack.push(parts[1]);
			}
			continue;
		}
		if (tok === "$upscope") {
			while (i < tokens.length && tokens[i] !== "$end") i++;
			if (i < tokens.length) i++;
			scopeStack.pop();
			continue;
		}
		if (tok === "$var") {
			const parts: string[] = [];
			while (i < tokens.length && tokens[i] !== "$end") {
				parts.push(tokens[i++]);
			}
			if (i < tokens.length) i++;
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
			const parts: string[] = [];
			while (i < tokens.length && tokens[i] !== "$end") {
				parts.push(tokens[i++]);
			}
			if (i < tokens.length) i++;
			if (parts.join(" ").includes("VCD dump limit reached")) {
				truncated = true;
			}
			continue;
		}
		if (tok.startsWith("$")) {
			// Skip `$date`, `$version`, etc.
			while (i < tokens.length && tokens[i] !== "$end") i++;
			if (i < tokens.length) i++;
		}
	}

	const displayNames = stripCommonTopPrefix(rawNames);
	for (let s = 0; s < signals.length; s++) {
		signals[s].name = displayNames[s];
	}

	const sigCount = signals.length;
	const hasStringOrReal = signals.some(
		(sig) => sig.kind === "string" || sig.kind === "real",
	);
	const currentValues = new Array<bigint>(sigCount).fill(0n);
	const currentMasks = new Array<bigint>(sigCount).fill(0n);
	const currentStrings: (string | undefined)[] = hasStringOrReal
		? signals.map((sig) => (sig.kind === "string" ? "" : undefined))
		: [];

	const snapshots: VcdSnapshot[] = [];
	let currentTime: number | null = null;
	let dirtySinceEmit = false;
	let sawAnyMask = false;

	const emitSnapshot = (timestamp: number) => {
		const snap: VcdSnapshot = {
			timestamp,
			values: [...currentValues],
		};
		if (sawAnyMask) {
			snap.masks = [...currentMasks];
		}
		if (hasStringOrReal) {
			snap.strings = [...currentStrings];
		}
		snapshots.push(snap);
		dirtySinceEmit = false;
	};

	// ── Value-change section ──
	while (i < tokens.length) {
		const tok = tokens[i++];

		if (tok === "$comment") {
			const parts: string[] = [];
			while (i < tokens.length && tokens[i] !== "$end") {
				parts.push(tokens[i++]);
			}
			if (i < tokens.length) i++;
			if (parts.join(" ").includes("VCD dump limit reached")) {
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
			// Skip any unknown directive block
			while (i < tokens.length && tokens[i] !== "$end") i++;
			if (i < tokens.length) i++;
			continue;
		}

		if (tok.startsWith("#")) {
			const nextTime = Number(tok.slice(1));
			if (!Number.isFinite(nextTime)) continue;
			if (currentTime === null) {
				currentTime = nextTime;
			} else if (nextTime !== currentTime) {
				if (snapshots.length === 0 || dirtySinceEmit) {
					emitSnapshot(currentTime);
				}
				currentTime = nextTime;
			}
			continue;
		}

		const first = tok[0];

		// Binary vector: `b<bits> <id>`
		if (first === "b" || first === "B") {
			if (i >= tokens.length) break;
			const id = tokens[i++];
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const bits = tok.slice(1);
			for (const idx of targets) {
				const [val, mask] = decodeVcdVector(bits, signals[idx].width);
				if (mask !== 0n) sawAnyMask = true;
				if (currentValues[idx] !== val || currentMasks[idx] !== mask) {
					currentValues[idx] = val;
					currentMasks[idx] = mask;
					dirtySinceEmit = true;
				}
			}
			continue;
		}

		// Real value: `r<value> <id>`
		if (first === "r" || first === "R") {
			if (i >= tokens.length) break;
			const id = tokens[i++];
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const realStr = tok.slice(1);
			for (const idx of targets) {
				if (hasStringOrReal && currentStrings[idx] !== realStr) {
					currentStrings[idx] = realStr;
					dirtySinceEmit = true;
				}
			}
			continue;
		}

		// String value: `s<escaped> <id>` (GTKWave / Celox)
		if (first === "s" || first === "S") {
			if (i >= tokens.length) break;
			const id = tokens[i++];
			const targets = idToSignals.get(id);
			if (!targets) continue;
			if (currentTime === null) currentTime = 0;
			const decoded = unescapeVcdString(tok.slice(1));
			for (const idx of targets) {
				if (hasStringOrReal && currentStrings[idx] !== decoded) {
					currentStrings[idx] = decoded;
					dirtySinceEmit = true;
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
			if (mask !== 0n) sawAnyMask = true;
			for (const idx of targets) {
				if (currentValues[idx] !== val || currentMasks[idx] !== mask) {
					currentValues[idx] = val;
					currentMasks[idx] = mask;
					dirtySinceEmit = true;
				}
			}
		}
	}

	// Always emit the final timestamp so the timeline reaches the end of the run.
	if (currentTime !== null && sigCount > 0) {
		if (
			snapshots.length === 0 ||
			dirtySinceEmit ||
			snapshots[snapshots.length - 1].timestamp !== currentTime
		) {
			emitSnapshot(currentTime);
		}
	}

	// Backfill zero masks on earlier snapshots if 4-state X/Z appeared later.
	if (sawAnyMask) {
		for (const snap of snapshots) {
			if (!snap.masks) {
				snap.masks = new Array<bigint>(sigCount).fill(0n);
			}
		}
	}

	const trace: VcdTrace = { signals, snapshots, rawVcd: vcd };
	if (timescale !== undefined) trace.timescale = timescale;
	if (truncated) trace.truncated = true;
	return trace;
}
