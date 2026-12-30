import type { TimedTestbenchOptions } from "./celox-compiler-protocol.js";
import { extractModuleNames, isSvPath } from "./hdl-source.js";

export const SV_RUN_TARGET_PREFIX = "sv:";

export function formatSvRunTarget(moduleName: string): string {
	return `${SV_RUN_TARGET_PREFIX}${moduleName}`;
}

export function parseSvRunTarget(target: string): string | null {
	if (!target.startsWith(SV_RUN_TARGET_PREFIX)) return null;
	const name = target.slice(SV_RUN_TARGET_PREFIX.length).trim();
	return name.length > 0 ? name : null;
}

/**
 * Collect distinct SystemVerilog module names across the workspace in
 * declaration order so the playground can offer direct `SV TB: <Module>`
 * run targets without requiring a `.test.ts` wrapper.
 */
export function collectSvRunTargets(
	files: readonly { path: string; content: string }[],
): string[] {
	const seen = new Set<string>();
	const names: string[] = [];
	for (const file of files) {
		if (!isSvPath(file.path)) continue;
		for (const name of extractModuleNames(file.content)) {
			if (!seen.has(name)) {
				seen.add(name);
				names.push(name);
			}
		}
	}
	return names;
}

/**
 * Parse playground `#run-args` for a direct SystemVerilog testbench run.
 *
 * Defaults to 4-state mode (`fourState: true`) and automatic VCD waveform
 * recording (`vcd: true`); `--2state` / `--two-state` switches to 2-state,
 * `--4state` / `--four-state` re-enables 4-state, `--no-vcd` disables auto
 * VCD (`$dumpvars` in SV still works), `--vcd` re-enables it, and
 * `--max-steps <N>` overrides the step limit.
 */
export function parseSvRunArgs(args: string): TimedTestbenchOptions {
	let fourState = true;
	let vcd = true;
	let maxSteps: number | undefined;
	const tokens = args.trim().split(/\s+/).filter(Boolean);
	for (let i = 0; i < tokens.length; i++) {
		const token = tokens[i];
		if (token === "--2state" || token === "--two-state") {
			fourState = false;
		} else if (token === "--4state" || token === "--four-state") {
			fourState = true;
		} else if (token === "--no-vcd") {
			vcd = false;
		} else if (token === "--vcd") {
			vcd = true;
		} else if (token === "--max-steps" && i + 1 < tokens.length) {
			const parsed = Number.parseInt(tokens[++i], 10);
			if (Number.isFinite(parsed) && parsed > 0) {
				maxSteps = parsed;
			}
		} else if (token.startsWith("--max-steps=")) {
			const parsed = Number.parseInt(token.slice("--max-steps=".length), 10);
			if (Number.isFinite(parsed) && parsed > 0) {
				maxSteps = parsed;
			}
		}
	}
	return maxSteps !== undefined
		? { fourState, vcd, maxSteps }
		: { fourState, vcd };
}
