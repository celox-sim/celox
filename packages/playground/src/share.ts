export interface PlaygroundShareState {
	v: 1;
	files: Record<string, string>;
	active?: string;
	target?: string;
	args?: string;
}

export const SHARE_HASH_PREFIX = "#share=";
const MAX_SHARE_ENCODED_CHARS = 128 * 1024;
const MAX_SHARE_DECODED_BYTES = 512 * 1024;
const MAX_SHARE_FILES = 64;

export function isSafeWorkspacePath(path: string): boolean {
	if (!path || path.length > 256) return false;
	if (path.startsWith("/") || path.startsWith("\\") || path.includes("\0")) {
		return false;
	}
	if (path.includes("\\")) return false;
	const segments = path.split("/");
	return segments.every(
		(segment) => segment.length > 0 && segment !== "." && segment !== "..",
	);
}

function bytesToBase64Url(bytes: Uint8Array): string {
	let binary = "";
	const chunkSize = 0x8000;
	for (let i = 0; i < bytes.length; i += chunkSize) {
		const chunk = bytes.subarray(i, i + chunkSize);
		binary += String.fromCharCode(...chunk);
	}
	return btoa(binary)
		.replace(/\+/g, "-")
		.replace(/\//g, "_")
		.replace(/=+$/, "");
}

function base64UrlToBytes(encoded: string): Uint8Array | null {
	if (!/^[A-Za-z0-9_-]*$/.test(encoded)) return null;
	const padded =
		encoded.replace(/-/g, "+").replace(/_/g, "/") +
		"=".repeat((4 - (encoded.length % 4)) % 4);
	try {
		const binary = atob(padded);
		const bytes = new Uint8Array(binary.length);
		for (let i = 0; i < binary.length; i++) {
			bytes[i] = binary.charCodeAt(i);
		}
		return bytes;
	} catch {
		return null;
	}
}

async function deflateRaw(bytes: Uint8Array): Promise<Uint8Array | null> {
	if (typeof CompressionStream !== "function") return null;
	try {
		const stream = new CompressionStream("deflate-raw");
		const writer = stream.writable.getWriter();
		const writePromise = writer
			.write(
				new Uint8Array(
					bytes.buffer,
					bytes.byteOffset,
					bytes.byteLength,
				) as BufferSource,
			)
			.then(() => writer.close());
		const reader = stream.readable.getReader();
		const chunks: Uint8Array[] = [];
		let total = 0;
		for (;;) {
			const { done, value } = await reader.read();
			if (done) break;
			chunks.push(value);
			total += value.byteLength;
		}
		await writePromise;
		const out = new Uint8Array(total);
		let offset = 0;
		for (const chunk of chunks) {
			out.set(chunk, offset);
			offset += chunk.byteLength;
		}
		return out;
	} catch {
		return null;
	}
}

async function inflateRaw(
	bytes: Uint8Array,
	maxBytes: number,
): Promise<Uint8Array | null> {
	if (typeof DecompressionStream !== "function") return null;
	try {
		const stream = new DecompressionStream("deflate-raw");
		const writer = stream.writable.getWriter();
		const writePromise = writer
			.write(
				new Uint8Array(
					bytes.buffer,
					bytes.byteOffset,
					bytes.byteLength,
				) as BufferSource,
			)
			.then(() => writer.close())
			.catch(() => {});
		const reader = stream.readable.getReader();
		const chunks: Uint8Array[] = [];
		let total = 0;
		for (;;) {
			const { done, value } = await reader.read();
			if (done) break;
			total += value.byteLength;
			if (total > maxBytes) {
				await reader.cancel();
				return null;
			}
			chunks.push(value);
		}
		await writePromise;
		const out = new Uint8Array(total);
		let offset = 0;
		for (const chunk of chunks) {
			out.set(chunk, offset);
			offset += chunk.byteLength;
		}
		return out;
	} catch {
		return null;
	}
}

function validateState(raw: unknown): PlaygroundShareState | null {
	if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
	const obj = raw as Record<string, unknown>;
	if (obj.v !== 1) return null;
	if (!obj.files || typeof obj.files !== "object" || Array.isArray(obj.files)) {
		return null;
	}
	const entries = Object.entries(obj.files as Record<string, unknown>);
	if (entries.length === 0 || entries.length > MAX_SHARE_FILES) return null;
	const files: Record<string, string> = {};
	for (const [path, content] of entries) {
		if (!isSafeWorkspacePath(path) || typeof content !== "string") {
			return null;
		}
		files[path] = content;
	}
	const state: PlaygroundShareState = { v: 1, files };
	if (typeof obj.active === "string" && Object.hasOwn(files, obj.active)) {
		state.active = obj.active;
	}
	if (typeof obj.target === "string") {
		state.target = obj.target;
	}
	if (typeof obj.args === "string") {
		state.args = obj.args;
	}
	return state;
}

export async function encodeShareHash(
	state: PlaygroundShareState,
): Promise<string> {
	const validated = validateState(state);
	if (!validated) {
		throw new Error("Invalid playground state for sharing");
	}
	const rawBytes = new TextEncoder().encode(JSON.stringify(validated));
	if (rawBytes.byteLength > MAX_SHARE_DECODED_BYTES) {
		throw new Error("Playground workspace is too large to encode in a URL");
	}
	const compressed = await deflateRaw(rawBytes);
	const useCompressed =
		compressed !== null && compressed.byteLength < rawBytes.byteLength;
	const prefix = useCompressed ? "z." : "u.";
	const encoded = bytesToBase64Url(useCompressed ? compressed : rawBytes);
	const hash = `${SHARE_HASH_PREFIX}${prefix}${encoded}`;
	if (hash.length > MAX_SHARE_ENCODED_CHARS) {
		throw new Error("Encoded playground URL exceeds maximum length");
	}
	return hash;
}

export async function decodeShareHash(
	hash: string,
): Promise<PlaygroundShareState | null> {
	const normalized = hash.startsWith("#") ? hash : `#${hash}`;
	if (!normalized.startsWith(SHARE_HASH_PREFIX)) return null;
	if (normalized.length > MAX_SHARE_ENCODED_CHARS) return null;

	const payload = normalized.slice(SHARE_HASH_PREFIX.length);
	const mode = payload.slice(0, 2);
	if (mode !== "z." && mode !== "u.") return null;

	const encoded = payload.slice(2);
	const bytes = base64UrlToBytes(encoded);
	if (!bytes) return null;

	let decodedBytes: Uint8Array | null;
	if (mode === "z.") {
		decodedBytes = await inflateRaw(bytes, MAX_SHARE_DECODED_BYTES);
	} else {
		if (bytes.byteLength > MAX_SHARE_DECODED_BYTES) return null;
		decodedBytes = bytes;
	}
	if (!decodedBytes) return null;

	try {
		const text = new TextDecoder("utf-8", { fatal: true }).decode(decodedBytes);
		return validateState(JSON.parse(text));
	} catch {
		return null;
	}
}

export function extractExampleParam(
	search: string,
	available: ReadonlySet<string>,
): string | null {
	const params = new URLSearchParams(search);
	const candidate = params.get("example");
	if (candidate && available.has(candidate)) {
		return candidate;
	}
	return null;
}

export function resolveSharedRunTarget(
	target: string | undefined,
	availableOptions: readonly string[],
): string {
	if (target && availableOptions.includes(target)) {
		return target;
	}
	if (availableOptions.includes("*")) {
		return "*";
	}
	return availableOptions[0] ?? "*";
}

export interface ShareLoadController {
	begin(): () => boolean;
	invalidate(): void;
	loadHash(
		hash: string,
		callbacks: {
			onApply: (state: PlaygroundShareState) => void;
			onInvalid?: () => void;
		},
		decode?: (hash: string) => Promise<PlaygroundShareState | null>,
	): Promise<boolean>;
}

export function createShareLoadController(): ShareLoadController {
	let generation = 0;

	const begin = () => {
		const token = ++generation;
		return () => token === generation;
	};

	const invalidate = () => {
		generation++;
	};

	return {
		begin,
		invalidate,
		async loadHash(hash, callbacks, decode = decodeShareHash) {
			if (!hash.startsWith(SHARE_HASH_PREFIX)) {
				invalidate();
				return false;
			}
			const isCurrent = begin();
			const shared = await decode(hash);
			if (!isCurrent()) {
				return false;
			}
			if (shared) {
				callbacks.onApply(shared);
				return true;
			}
			callbacks.onInvalid?.();
			return false;
		},
	};
}
